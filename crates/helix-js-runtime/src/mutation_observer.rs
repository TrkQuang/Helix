//! WHATWG DOM §4.3 `MutationObserver` registry with bounded record queues and microtask delivery.

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use helix_dom::{Document, NodeId};
use helix_js::{JsError, JsHostCallback, JsValue};
use helix_js_bindings::{arg_at, require_args, to_boolean, to_dom_string, DomExceptionName};

use crate::dom_bindings::{node_desc_to_js, require_node_key};
use crate::dom_host::SharedDomHost;

/// Normalized `MutationObserverInit` options.
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ObserverOptions {
    /// Observe direct child additions/removals.
    pub child_list: bool,
    /// Observe attribute mutations.
    pub attributes: bool,
    /// Observe `Text` / `Comment` data changes.
    pub character_data: bool,
    /// Extend observation to all descendants.
    pub subtree: bool,
    /// Include `oldValue` on attribute records.
    pub attribute_old_value: bool,
    /// Include `oldValue` on characterData records.
    pub character_data_old_value: bool,
    /// Optional allow-list of attribute names.
    pub attribute_filter: Option<HashSet<String>>,
}

/// Queued `MutationRecord` payload waiting for microtask delivery or `takeRecords()`.
#[derive(Clone, Debug)]
pub struct MutationRecordData {
    /// `"childList"`, `"attributes"`, or `"characterData"`.
    pub kind: &'static str,
    /// Target DOM node.
    pub target: NodeId,
    /// Added child nodes (`childList`).
    pub added_nodes: Vec<NodeId>,
    /// Removed child nodes (`childList`).
    pub removed_nodes: Vec<NodeId>,
    /// Changed attribute name (`attributes`).
    pub attribute_name: Option<String>,
    /// Previous attribute or character data value when requested.
    pub old_value: Option<String>,
}

struct Registration {
    target: NodeId,
    options: ObserverOptions,
}

struct ObserverEntry {
    registrations: Vec<Registration>,
    records: Vec<MutationRecordData>,
}

/// Per-document registry tracking live `MutationObserver`s and bounded record queues.
#[derive(Default)]
pub struct MutationObserverRegistry {
    next_id: u64,
    observers: BTreeMap<u64, ObserverEntry>,
    queued_count: usize,
    /// Total records dropped after hitting `max_mutation_records`.
    pub dropped_records: u64,
}

impl MutationObserverRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self {
            next_id: 1,
            observers: BTreeMap::new(),
            queued_count: 0,
            dropped_records: 0,
        }
    }

    /// Allocates a new observer ID.
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id.saturating_add(1);
        self.observers.entry(id).or_insert_with(|| ObserverEntry {
            registrations: Vec::new(),
            records: Vec::new(),
        });
        id
    }

    /// Registers or replaces observation options for `(observer_id, target)`.
    pub fn observe(&mut self, observer_id: u64, target: NodeId, options: ObserverOptions) {
        let entry = self
            .observers
            .entry(observer_id)
            .or_insert_with(|| ObserverEntry {
                registrations: Vec::new(),
                records: Vec::new(),
            });
        if let Some(existing) = entry.registrations.iter_mut().find(|r| r.target == target) {
            existing.options = options;
        } else {
            entry.registrations.push(Registration { target, options });
        }
    }

    /// Removes all registrations and pending records for `observer_id`.
    pub fn disconnect(&mut self, observer_id: u64) {
        if let Some(entry) = self.observers.get_mut(&observer_id) {
            self.queued_count = self.queued_count.saturating_sub(entry.records.len());
            entry.registrations.clear();
            entry.records.clear();
        }
    }

    /// Drains pending records synchronously for `takeRecords()`.
    pub fn take_records(&mut self, observer_id: u64) -> Vec<MutationRecordData> {
        let Some(entry) = self.observers.get_mut(&observer_id) else {
            return Vec::new();
        };
        let taken = std::mem::take(&mut entry.records);
        self.queued_count = self.queued_count.saturating_sub(taken.len());
        taken
    }

    /// Returns `true` if any observer has pending records awaiting delivery.
    pub fn has_pending(&self) -> bool {
        self.queued_count > 0
    }

    /// Drains all observers that currently have pending records in creation order.
    pub fn drain_all_pending(&mut self) -> Vec<(u64, Vec<MutationRecordData>)> {
        let mut out = Vec::new();
        for (&id, entry) in &mut self.observers {
            if !entry.records.is_empty() {
                let batch = std::mem::take(&mut entry.records);
                self.queued_count = self.queued_count.saturating_sub(batch.len());
                out.push((id, batch));
            }
        }
        out
    }

    /// Queues a `childList` mutation record on matching observers.
    pub fn notify_child_list(
        &mut self,
        doc: &Document,
        target: NodeId,
        added: &[NodeId],
        removed: &[NodeId],
        max_records: usize,
    ) {
        if self.observers.is_empty() || (added.is_empty() && removed.is_empty()) {
            return;
        }
        for entry in self.observers.values_mut() {
            let matched = entry.registrations.iter().any(|r| {
                r.options.child_list
                    && (r.target == target || (r.options.subtree && doc.contains(r.target, target)))
            });
            if matched {
                if self.queued_count >= max_records {
                    self.dropped_records += 1;
                    continue;
                }
                entry.records.push(MutationRecordData {
                    kind: "childList",
                    target,
                    added_nodes: added.to_vec(),
                    removed_nodes: removed.to_vec(),
                    attribute_name: None,
                    old_value: None,
                });
                self.queued_count += 1;
            }
        }
    }

    /// Queues an `attributes` mutation record on matching observers.
    pub fn notify_attribute(
        &mut self,
        doc: &Document,
        target: NodeId,
        name: &str,
        old_value: Option<&str>,
        max_records: usize,
    ) {
        if self.observers.is_empty() {
            return;
        }
        let lower = name.to_ascii_lowercase();
        for entry in self.observers.values_mut() {
            let reg = entry.registrations.iter().find(|r| {
                r.options.attributes
                    && (r.target == target || (r.options.subtree && doc.contains(r.target, target)))
                    && r.options
                        .attribute_filter
                        .as_ref()
                        .is_none_or(|f| f.contains(&lower) || f.contains(name))
            });
            if let Some(r) = reg {
                if self.queued_count >= max_records {
                    self.dropped_records += 1;
                    continue;
                }
                entry.records.push(MutationRecordData {
                    kind: "attributes",
                    target,
                    added_nodes: Vec::new(),
                    removed_nodes: Vec::new(),
                    attribute_name: Some(lower.clone()),
                    old_value: if r.options.attribute_old_value {
                        old_value.map(ToOwned::to_owned)
                    } else {
                        None
                    },
                });
                self.queued_count += 1;
            }
        }
    }

    /// Queues a `characterData` mutation record on matching observers.
    pub fn notify_character_data(
        &mut self,
        doc: &Document,
        target: NodeId,
        old_value: Option<&str>,
        max_records: usize,
    ) {
        if self.observers.is_empty() {
            return;
        }
        for entry in self.observers.values_mut() {
            let reg = entry.registrations.iter().find(|r| {
                r.options.character_data
                    && (r.target == target || (r.options.subtree && doc.contains(r.target, target)))
            });
            if let Some(r) = reg {
                if self.queued_count >= max_records {
                    self.dropped_records += 1;
                    continue;
                }
                entry.records.push(MutationRecordData {
                    kind: "characterData",
                    target,
                    added_nodes: Vec::new(),
                    removed_nodes: Vec::new(),
                    attribute_name: None,
                    old_value: if r.options.character_data_old_value {
                        old_value.map(ToOwned::to_owned)
                    } else {
                        None
                    },
                });
                self.queued_count += 1;
            }
        }
    }

    /// Clears all observers and pending records (called on document disposal).
    pub fn clear_all(&mut self) {
        self.observers.clear();
        self.queued_count = 0;
    }
}

/// Serializes a list of [`MutationRecordData`] into JS descriptors for callback/takeRecords.
///
/// # Errors
/// Returns [`JsError`] if interning any node handle fails.
pub fn records_to_js(
    host: &SharedDomHost,
    records: &[MutationRecordData],
) -> Result<JsValue, JsError> {
    let mut out = Vec::with_capacity(records.len());
    for rec in records {
        let target_desc = node_desc_to_js(host, Some(rec.target))?;
        let mut added = Vec::with_capacity(rec.added_nodes.len());
        for &n in &rec.added_nodes {
            added.push(node_desc_to_js(host, Some(n))?);
        }
        let mut removed = Vec::with_capacity(rec.removed_nodes.len());
        for &n in &rec.removed_nodes {
            removed.push(node_desc_to_js(host, Some(n))?);
        }
        out.push(JsValue::Object(vec![
            (String::from("type"), JsValue::String(rec.kind.to_owned())),
            (String::from("target"), target_desc),
            (String::from("addedNodes"), JsValue::Array(added)),
            (String::from("removedNodes"), JsValue::Array(removed)),
            (
                String::from("attributeName"),
                rec.attribute_name
                    .clone()
                    .map_or(JsValue::Null, JsValue::String),
            ),
            (
                String::from("oldValue"),
                rec.old_value.clone().map_or(JsValue::Null, JsValue::String),
            ),
        ]));
    }
    Ok(JsValue::Array(out))
}

fn parse_observer_options(val: &JsValue) -> Result<ObserverOptions, JsError> {
    let JsValue::Object(entries) = val else {
        return Err(DomExceptionName::TypeError
            .into_js_error("MutationObserver.observe: options must be an object"));
    };
    let get = |k: &str| entries.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let mut opts = ObserverOptions {
        child_list: get("childList").is_some_and(to_boolean),
        attributes: get("attributes").is_some_and(to_boolean),
        character_data: get("characterData").is_some_and(to_boolean),
        subtree: get("subtree").is_some_and(to_boolean),
        attribute_old_value: get("attributeOldValue").is_some_and(to_boolean),
        character_data_old_value: get("characterDataOldValue").is_some_and(to_boolean),
        attribute_filter: None,
    };
    let has_attr_flag = get("attributes").is_some();
    let has_cd_flag = get("characterData").is_some();
    if let Some(JsValue::Array(items)) = get("attributeFilter") {
        let mut set = HashSet::new();
        for item in items {
            set.insert(to_dom_string(item)?.to_ascii_lowercase());
        }
        opts.attribute_filter = Some(set);
        if !has_attr_flag {
            opts.attributes = true;
        }
    }
    if opts.attribute_old_value && !has_attr_flag {
        opts.attributes = true;
    }
    if opts.character_data_old_value && !has_cd_flag {
        opts.character_data = true;
    }
    if !opts.child_list && !opts.attributes && !opts.character_data {
        return Err(DomExceptionName::TypeError.into_js_error(
            "MutationObserver.observe: at least one of childList, attributes, or characterData must be true",
        ));
    }
    Ok(opts)
}

fn parse_obs_id(val: &JsValue) -> Result<u64, JsError> {
    match val {
        JsValue::String(s) => s
            .parse::<u64>()
            .map_err(|_| DomExceptionName::TypeError.into_js_error("invalid observer id")),
        _ => Err(DomExceptionName::TypeError.into_js_error("invalid observer id")),
    }
}

/// Registers `MutationObserver` bridge functions.
pub fn build_mutation_observer_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("moAlloc"),
            Box::new(move |_| {
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                Ok(JsValue::String(
                    st.mutation_observers.alloc_id().to_string(),
                ))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("moObserve"),
            Box::new(move |args| {
                require_args("MutationObserver.observe", args, 3)?;
                let id = parse_obs_id(arg_at(args, 0))?;
                let target_key = require_node_key(args, 1, "MutationObserver.observe")?;
                let opts = parse_observer_options(arg_at(args, 2))?;
                let mut st = h.borrow_mut();
                let target_id = st.resolve_node_key(&target_key)?;
                st.mutation_observers.observe(id, target_id, opts);
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("moDisconnect"),
            Box::new(move |args| {
                if let Ok(id) = parse_obs_id(arg_at(args, 0)) {
                    h.borrow_mut().mutation_observers.disconnect(id);
                }
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("moTakeRecords"),
            Box::new(move |args| {
                let id = parse_obs_id(arg_at(args, 0))?;
                let batch = h.borrow_mut().mutation_observers.take_records(id);
                records_to_js(&h, &batch)
            }),
        ));
    }
    fns
}
