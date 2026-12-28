// Read-only inspection + explicit inline CSS editing for Helix DevTools.
// Zero page globals added. Bounded node count, depth, attribute count, and JSON size.
(() => {
  const MODE = __MODE__;
  const SELECTOR = __SELECTOR__;
  const PROP = __PROP__;
  const VALUE = __VALUE__;

  const MAX_NODES = 500;
  const MAX_DEPTH = 12;
  const MAX_TEXT = 80;
  const MAX_ATTRS = 40;
  const MAX_JSON_LEN = 65536;
  const STYLE_PROPS = [
    "display",
    "position",
    "width",
    "height",
    "margin",
    "padding",
    "border",
    "color",
    "background-color",
    "font-family",
    "font-size",
    "font-weight",
    "line-height",
    "opacity",
    "z-index",
    "flex-direction",
    "justify-content",
    "align-items",
    "overflow",
    "visibility"
  ];

  function clip(text, max) {
    if (!text) return "";
    const s = String(text).replace(/\s+/g, " ").trim();
    return s.length > max ? s.slice(0, max - 1) + "\u2026" : s;
  }

  function escIdent(id) {
    if (typeof CSS !== "undefined" && typeof CSS.escape === "function") {
      return CSS.escape(id);
    }
    return String(id).replace(/[^a-zA-Z0-9_-]/g, "\\$&");
  }

  function uniqueSelector(el) {
    if (!el || el.nodeType !== 1) return "";
    if (el.id) {
      const candidate = "#" + escIdent(el.id);
      try {
        if (document.querySelectorAll(candidate).length === 1) {
          return candidate;
        }
      } catch (_e) {
        // Fallback to structural path below.
      }
    }
    const parts = [];
    let cur = el;
    let steps = 0;
    while (cur && cur.nodeType === 1 && steps < 16) {
      steps += 1;
      const tag = cur.tagName.toLowerCase();
      if (tag === "html" || tag === "body") {
        parts.push(tag);
        break;
      }
      const parent = cur.parentElement;
      if (!parent) {
        parts.push(tag);
        break;
      }
      let idx = 1;
      let sib = cur.previousElementSibling;
      while (sib) {
        if (sib.tagName === cur.tagName) idx += 1;
        sib = sib.previousElementSibling;
      }
      let hasSameSibling = idx > 1;
      if (!hasSameSibling) {
        let next = cur.nextElementSibling;
        while (next) {
          if (next.tagName === cur.tagName) {
            hasSameSibling = true;
            break;
          }
          next = next.nextElementSibling;
        }
      }
      parts.push(hasSameSibling ? tag + ":nth-of-type(" + idx + ")" : tag);
      cur = parent;
    }
    parts.reverse();
    return parts.join(" > ");
  }

  function textPreview(el) {
    if (!el || el.nodeType !== 1) return "";
    let acc = "";
    for (let i = 0; i < el.childNodes.length && acc.length < MAX_TEXT * 2; i += 1) {
      const child = el.childNodes[i];
      if (child.nodeType === 3 && child.nodeValue) {
        acc += " " + child.nodeValue;
      }
    }
    return clip(acc, MAX_TEXT);
  }

  function classPreview(el) {
    if (!el || typeof el.className !== "string") return "";
    return clip(el.className, 64);
  }

  function readComputed(el) {
    const out = [];
    if (typeof window.getComputedStyle !== "function") return out;
    const cs = window.getComputedStyle(el);
    if (!cs) return out;
    for (let i = 0; i < STYLE_PROPS.length; i += 1) {
      const name = STYLE_PROPS[i];
      const val = cs.getPropertyValue(name);
      if (val) out.push([name, clip(val, 120)]);
    }
    return out;
  }

  function readInline(el) {
    const out = [];
    if (!el || !el.style) return out;
    const len = Math.min(el.style.length || 0, MAX_ATTRS);
    for (let i = 0; i < len; i += 1) {
      const name = el.style[i];
      if (!name) continue;
      out.push([name, clip(el.style.getPropertyValue(name), 120)]);
    }
    return out;
  }

  function boundedStringify(payload) {
    const json = JSON.stringify(payload);
    if (json.length <= MAX_JSON_LEN) return json;
    if (payload && payload.mode === "snapshot" && Array.isArray(payload.nodes)) {
      payload.truncated = true;
      while (payload.nodes.length > 0) {
        payload.nodes.pop();
        const next = JSON.stringify(payload);
        if (next.length <= MAX_JSON_LEN) return next;
      }
    }
    return JSON.stringify({ ok: false, error: "DevTools payload exceeded size cap" });
  }

  try {
    if (MODE === "snapshot") {
      const root = document.documentElement;
      if (!root) {
        return JSON.stringify({ ok: false, error: "No document element" });
      }
      const nodes = [];
      let truncated = false;
      const stack = [{ el: root, depth: 0 }];
      while (stack.length > 0) {
        if (nodes.length >= MAX_NODES) {
          truncated = true;
          break;
        }
        const entry = stack.pop();
        const el = entry.el;
        const depth = entry.depth;
        if (!el || el.nodeType !== 1) continue;
        const tag = el.tagName.toLowerCase();
        const childCount = el.children ? el.children.length : 0;
        nodes.push({
          depth: depth,
          tag: tag,
          id: clip(el.id || "", 48),
          classes: classPreview(el),
          text: textPreview(el),
          selector: uniqueSelector(el),
          children: childCount
        });
        if (depth >= MAX_DEPTH) {
          if (childCount > 0) truncated = true;
          continue;
        }
        for (let i = childCount - 1; i >= 0; i -= 1) {
          stack.push({ el: el.children[i], depth: depth + 1 });
        }
      }
      return boundedStringify({
        ok: true,
        mode: "snapshot",
        truncated: truncated,
        nodes: nodes
      });
    }

    if (MODE === "inspect") {
      if (!SELECTOR) {
        return JSON.stringify({ ok: false, error: "Empty selector" });
      }
      const el = document.querySelector(SELECTOR);
      if (!el) {
        return JSON.stringify({ ok: false, error: "Element not found" });
      }
      const attrs = [];
      const rawAttrs = el.attributes;
      const attrLen = rawAttrs ? Math.min(rawAttrs.length, MAX_ATTRS) : 0;
      for (let i = 0; i < attrLen; i += 1) {
        const a = rawAttrs[i];
        attrs.push([clip(a.name, 48), clip(a.value, 160)]);
      }
      const rect = typeof el.getBoundingClientRect === "function"
        ? el.getBoundingClientRect()
        : { x: 0, y: 0, width: 0, height: 0 };
      return boundedStringify({
        ok: true,
        mode: "inspect",
        selector: uniqueSelector(el),
        tag: el.tagName.toLowerCase(),
        attributes: attrs,
        computed: readComputed(el),
        inline: readInline(el),
        box: {
          x: Math.round((rect.x || 0) * 10) / 10,
          y: Math.round((rect.y || 0) * 10) / 10,
          width: Math.round((rect.width || 0) * 10) / 10,
          height: Math.round((rect.height || 0) * 10) / 10
        }
      });
    }

    if (MODE === "set_style") {
      if (!SELECTOR) {
        return JSON.stringify({ ok: false, error: "Empty selector" });
      }
      if (!/^-?[a-zA-Z][a-zA-Z0-9-]*$/.test(PROP)) {
        return JSON.stringify({ ok: false, error: "Invalid CSS property name" });
      }
      const el = document.querySelector(SELECTOR);
      if (!el || !el.style) {
        return JSON.stringify({ ok: false, error: "Element not found" });
      }
      if (VALUE === "") {
        el.style.removeProperty(PROP);
      } else {
        el.style.setProperty(PROP, VALUE);
      }
      return boundedStringify({
        ok: true,
        mode: "set_style",
        selector: uniqueSelector(el),
        property: PROP,
        value: el.style.getPropertyValue(PROP),
        computed: readComputed(el),
        inline: readInline(el)
      });
    }

    return JSON.stringify({ ok: false, error: "Unsupported DevTools mode" });
  } catch (err) {
    return JSON.stringify({
      ok: false,
      error: clip(err && err.message ? err.message : String(err), 200)
    });
  }
})()
