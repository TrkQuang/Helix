// Private Web IDL bootstrap executed strictly inside (function(__helix_bridge) { ... }).
// Zero `__helix_*` bridge symbols are attached to `globalThis`.

const BRIDGE = __helix_bridge;
const NODE_KEY = Symbol("helix.nodeKey");
const USE_WEAK = typeof WeakRef === "function" && typeof FinalizationRegistry === "function";

const wrapperCache = new Map();
const finalizer = USE_WEAK
  ? new FinalizationRegistry((key) => {
      const entry = wrapperCache.get(key);
      if (entry && entry.deref() === undefined) {
        wrapperCache.delete(key);
      }
      try { BRIDGE.releaseHandle(key); } catch (_) {}
    })
  : null;

function requireKey(obj) {
  if (!obj || typeof obj !== "object" || !obj[NODE_KEY]) {
    throw new TypeError("Illegal invocation");
  }
  return obj[NODE_KEY];
}

// --- Web IDL prototype hierarchy ---
class EventTarget {}

class Node extends EventTarget {
  get nodeType() { return BRIDGE.nodeInfo(requireKey(this)).nodeType; }
  get nodeName() { return BRIDGE.nodeInfo(requireKey(this)).nodeName; }
  get isConnected() { return BRIDGE.nodeInfo(requireKey(this)).isConnected; }
  hasChildNodes() { return BRIDGE.nodeInfo(requireKey(this)).hasChildNodes; }
  get nodeValue() { return BRIDGE.nodeValueGet(requireKey(this)); }
  set nodeValue(v) { BRIDGE.nodeValueSet(requireKey(this), v); }
  get textContent() { return BRIDGE.nodeTextContentGet(requireKey(this)); }
  set textContent(v) { BRIDGE.nodeTextContentSet(requireKey(this), v); }
  get parentNode() { return wrapDesc(BRIDGE.parentNode(requireKey(this))); }
  get parentElement() { return wrapDesc(BRIDGE.parentElement(requireKey(this))); }
  get firstChild() { return wrapDesc(BRIDGE.firstChild(requireKey(this))); }
  get lastChild() { return wrapDesc(BRIDGE.lastChild(requireKey(this))); }
  get nextSibling() { return wrapDesc(BRIDGE.nextSibling(requireKey(this))); }
  get previousSibling() { return wrapDesc(BRIDGE.previousSibling(requireKey(this))); }
  get childNodes() { return BRIDGE.childNodes(requireKey(this)).map(wrapDesc); }
  get ownerDocument() {
    if (this.nodeType === 9) return null;
    return globalThis.document;
  }
}

class CharacterData extends Node {
  get data() { return this.nodeValue || ""; }
  set data(v) { this.nodeValue = v; }
  get length() { return this.data.length; }
}
class Text extends CharacterData {}
class Comment extends CharacterData {}
class DocumentType extends Node {}
class DocumentFragment extends Node {}

class Element extends Node {
  get tagName() { return BRIDGE.elemTagName(requireKey(this)); }
  get localName() { return BRIDGE.elemLocalName(requireKey(this)); }
  get id() { return BRIDGE.elemGetAttr(requireKey(this), "id") || ""; }
  set id(v) { BRIDGE.elemSetAttr(requireKey(this), "id", String(v)); }
  get className() { return BRIDGE.elemGetAttr(requireKey(this), "class") || ""; }
  set className(v) { BRIDGE.elemSetAttr(requireKey(this), "class", String(v)); }
}

class HTMLElement extends Element {}

class Document extends Node {
  get documentElement() { return wrapDesc(BRIDGE.docElement()); }
  get head() { return wrapDesc(BRIDGE.docHead()); }
  get body() { return wrapDesc(BRIDGE.docBody()); }
  get title() { return BRIDGE.docGetTitle(); }
  set title(v) { BRIDGE.docSetTitle(String(v)); }
  get URL() { return BRIDGE.docUrl(); }
  get documentURI() { return BRIDGE.docUrl(); }
  createElement(tag) { return wrapDesc(BRIDGE.createElement(String(tag))); }
  createTextNode(data = "") { return wrapDesc(BRIDGE.createTextNode(String(data))); }
  createComment(data = "") { return wrapDesc(BRIDGE.createComment(String(data))); }
  createDocumentFragment() { return wrapDesc(BRIDGE.createDocumentFragment()); }
}

function protoForNodeType(nodeType) {
  switch (nodeType) {
    case 1: return HTMLElement.prototype;
    case 3: return Text.prototype;
    case 8: return Comment.prototype;
    case 9: return Document.prototype;
    case 10: return DocumentType.prototype;
    case 11: return DocumentFragment.prototype;
    default: return Node.prototype;
  }
}

function wrapDesc(desc) {
  if (!desc || typeof desc !== "object" || !desc.key) return null;
  const key = desc.key;
  const cached = wrapperCache.get(key);
  if (cached) {
    const obj = USE_WEAK ? cached.deref() : cached;
    if (obj) return obj;
    wrapperCache.delete(key);
  }
  const wrapper = Object.create(protoForNodeType(desc.nodeType));
  Object.defineProperty(wrapper, NODE_KEY, {
    value: key,
    writable: false,
    enumerable: false,
    configurable: false,
  });
  if (USE_WEAK) {
    wrapperCache.set(key, new WeakRef(wrapper));
    finalizer.register(wrapper, key);
  } else {
    wrapperCache.set(key, wrapper);
  }
  return wrapper;
}

const docObj = wrapDesc(BRIDGE.docRoot());

Object.assign(globalThis, {
  EventTarget,
  Node,
  CharacterData,
  Text,
  Comment,
  DocumentType,
  DocumentFragment,
  Element,
  HTMLElement,
  Document,
  document: docObj,
});

return {
  wrapDesc,
  clearCache() {
    wrapperCache.clear();
  },
  cacheSize() {
    let alive = 0;
    for (const [k, v] of wrapperCache) {
      if (USE_WEAK) {
        if (v.deref() !== undefined) alive++;
        else wrapperCache.delete(k);
      } else {
        alive++;
      }
    }
    return alive;
  },
};
