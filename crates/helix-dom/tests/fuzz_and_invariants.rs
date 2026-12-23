//! Deterministic mutation, fragment, template, and event fuzzing for `helix-dom`.

use helix_dom::{Document, NodeId};
use helix_events::{AddEventListenerOptions, Event, EventInit, ListenerId};

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn pick(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }
}

#[test]
fn deterministic_dom_mutation_and_fragment_fuzzer_2500_ops() {
    let mut rng = Rng(0xD0A4_2026_F022_0001);
    let mut doc = Document::new();
    let root_div = doc.create_element("div").unwrap();
    doc.append_child(doc.root(), root_div).unwrap();
    let mut pool: Vec<NodeId> = vec![root_div];
    let tags = ["div", "span", "p", "b", "template", "table"];

    for step in 0_u64..2_500 {
        let op = rng.pick(8);
        match op {
            0 => {
                // Create element/text/comment/fragment.
                let id = match rng.pick(4) {
                    0 => doc.create_element(tags[rng.pick(tags.len())]).unwrap(),
                    1 => doc.create_text("txt").unwrap(),
                    2 => doc.create_comment("c").unwrap(),
                    _ => doc.create_document_fragment().unwrap(),
                };
                if pool.len() < 120 {
                    pool.push(id);
                }
            }
            1 => {
                // append_child (errors expected on invalid hierarchy).
                let p = pool[rng.pick(pool.len())];
                let c = pool[rng.pick(pool.len())];
                let _ = doc.append_child(p, c);
            }
            2 => {
                // insert_before
                let p = pool[rng.pick(pool.len())];
                let c = pool[rng.pick(pool.len())];
                let r = doc.first_child(p);
                let _ = doc.insert_before(p, c, r);
            }
            3 => {
                // remove_child
                let p = pool[rng.pick(pool.len())];
                if let Some(c) = doc.first_child(p) {
                    let _ = doc.remove_child(p, c);
                }
            }
            4 => {
                // replace_child
                let p = pool[rng.pick(pool.len())];
                let n = pool[rng.pick(pool.len())];
                if let Some(o) = doc.last_child(p) {
                    let _ = doc.replace_child(p, n, o);
                }
            }
            5 => {
                // clone_node (deep or shallow)
                if pool.len() < 140 {
                    let src = pool[rng.pick(pool.len())];
                    if let Ok(cloned) = doc.clone_node(src, rng.pick(2) == 0) {
                        pool.push(cloned);
                    }
                }
            }
            6 => {
                // normalize or parse HTML fragment into random element
                let target = pool[rng.pick(pool.len())];
                if rng.pick(2) == 0 {
                    doc.normalize(target);
                } else if let Ok(frag) = doc.parse_html_fragment(target, "<p>a<b>b</p><i>c</i>") {
                    let _ = doc.append_child(target, frag);
                }
            }
            _ => {
                // register listener & dispatch bubbling event
                let target = pool[rng.pick(pool.len())];
                let _ = doc.add_event_listener(
                    target,
                    "fuzz",
                    ListenerId(step),
                    AddEventListenerOptions {
                        capture: rng.pick(2) == 0,
                        once: true,
                        passive: rng.pick(2) == 0,
                    },
                );
                let mut ev = Event::new(
                    "fuzz",
                    EventInit {
                        bubbles: true,
                        cancelable: true,
                        composed: false,
                    },
                );
                let _ = doc.dispatch_event(target, &mut ev, |_d, e, _id| {
                    if rng.pick(4) == 0 {
                        e.stop_propagation();
                    }
                });
            }
        }

        if step % 50 == 0 {
            doc.validate_invariants()
                .expect("DOM invariants must hold throughout fuzz run");
        }
    }
    doc.validate_invariants().unwrap();
}
