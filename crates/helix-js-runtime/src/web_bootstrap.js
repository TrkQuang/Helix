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
  appendChild(child) { return wrapDesc(BRIDGE.appendChild(requireKey(this), requireKey(child))); }
  insertBefore(node, ref) {
    const refKey = (ref === null || ref === undefined) ? null : requireKey(ref);
    return wrapDesc(BRIDGE.insertBefore(requireKey(this), requireKey(node), refKey));
  }
  removeChild(child) { return wrapDesc(BRIDGE.removeChild(requireKey(this), requireKey(child))); }
  replaceChild(newChild, oldChild) {
    return wrapDesc(BRIDGE.replaceChild(requireKey(this), requireKey(newChild), requireKey(oldChild)));
  }
  cloneNode(deep = false) { return wrapDesc(BRIDGE.cloneNode(requireKey(this), Boolean(deep))); }
  contains(other) {
    if (!other || !other[NODE_KEY]) return false;
    return BRIDGE.nodeContains(requireKey(this), other[NODE_KEY]);
  }
  normalize() { BRIDGE.nodeNormalize(requireKey(this)); }
}

function appendOrPrepend(parent, items, prepend) {
  const frag = globalThis.document.createDocumentFragment();
  for (const item of items) {
    const node = (item && item[NODE_KEY]) ? item : globalThis.document.createTextNode(String(item));
    frag.appendChild(node);
  }
  if (prepend) {
    parent.insertBefore(frag, parent.firstChild);
  } else {
    parent.appendChild(frag);
  }
}

function validateToken(tok) {
  if (tok === "") {
    const e = new Error("The token provided must not be empty.");
    e.name = "SyntaxError";
    throw e;
  }
  if (/\s/.test(tok)) {
    const e = new Error("The token provided contains ASCII whitespace.");
    e.name = "InvalidCharacterError";
    throw e;
  }
}

function readClassTokens(el) {
  const raw = BRIDGE.elemGetAttr(requireKey(el), "class");
  if (!raw) return [];
  const seen = new Set();
  const out = [];
  for (const part of raw.split(/\s+/)) {
    if (part && !seen.has(part)) {
      seen.add(part);
      out.push(part);
    }
  }
  return out;
}

class DOMTokenList {
  constructor(el) { this._el = el; }
  get length() { return readClassTokens(this._el).length; }
  get value() { return BRIDGE.elemGetAttr(requireKey(this._el), "class") || ""; }
  set value(v) { BRIDGE.elemSetAttr(requireKey(this._el), "class", String(v)); }
  item(i) {
    const arr = readClassTokens(this._el);
    return (i >= 0 && i < arr.length) ? arr[i] : null;
  }
  contains(tok) { return readClassTokens(this._el).includes(String(tok)); }
  add(...tokens) {
    const cur = readClassTokens(this._el);
    for (const t of tokens) {
      const s = String(t);
      validateToken(s);
      if (!cur.includes(s)) cur.push(s);
    }
    this.value = cur.join(" ");
  }
  remove(...tokens) {
    const rem = new Set(tokens.map((t) => { const s = String(t); validateToken(s); return s; }));
    const cur = readClassTokens(this._el).filter((c) => !rem.has(c));
    this.value = cur.join(" ");
  }
  toggle(tok, force) {
    const s = String(tok);
    validateToken(s);
    const has = this.contains(s);
    if (force === undefined) {
      if (has) { this.remove(s); return false; }
      this.add(s); return true;
    }
    if (force) { this.add(s); return true; }
    this.remove(s); return false;
  }
  replace(oldTok, newTok) {
    const o = String(oldTok), n = String(newTok);
    validateToken(o); validateToken(n);
    const cur = readClassTokens(this._el);
    const idx = cur.indexOf(o);
    if (idx === -1) return false;
    cur[idx] = n;
    const dedup = [];
    for (const item of cur) if (!dedup.includes(item)) dedup.push(item);
    this.value = dedup.join(" ");
    return true;
  }
  toString() { return this.value; }
}

const classListCache = new WeakMap();

class CharacterData extends Node {
  get data() { return this.nodeValue || ""; }
  set data(v) { this.nodeValue = v; }
  get length() { return this.data.length; }
}
class Text extends CharacterData {}
class Comment extends CharacterData {}
class DocumentType extends Node {}
class DocumentFragment extends Node {
  get children() { return BRIDGE.elemChildren(requireKey(this)).map(wrapDesc); }
  get firstElementChild() { return wrapDesc(BRIDGE.firstElementChild(requireKey(this))); }
  get lastElementChild() { return wrapDesc(BRIDGE.lastElementChild(requireKey(this))); }
  get childElementCount() { return this.children.length; }
  append(...nodes) { appendOrPrepend(this, nodes, false); }
  prepend(...nodes) { appendOrPrepend(this, nodes, true); }
  querySelector(sel) { return wrapDesc(BRIDGE.querySelector(requireKey(this), String(sel))); }
  querySelectorAll(sel) { return BRIDGE.querySelectorAll(requireKey(this), String(sel)).map(wrapDesc); }
}

class Element extends Node {
  get tagName() { return BRIDGE.elemTagName(requireKey(this)); }
  get localName() { return BRIDGE.elemLocalName(requireKey(this)); }
  get id() { return BRIDGE.elemGetAttr(requireKey(this), "id") || ""; }
  set id(v) { BRIDGE.elemSetAttr(requireKey(this), "id", String(v)); }
  get className() { return BRIDGE.elemGetAttr(requireKey(this), "class") || ""; }
  set className(v) { BRIDGE.elemSetAttr(requireKey(this), "class", String(v)); }
  get classList() {
    let cl = classListCache.get(this);
    if (!cl) { cl = new DOMTokenList(this); classListCache.set(this, cl); }
    return cl;
  }
  get attributes() {
    const list = BRIDGE.elemAttrs(requireKey(this));
    list.getNamedItem = (name) => list.find((a) => a.name === String(name).toLowerCase()) || null;
    return list;
  }
  getAttribute(name) { return BRIDGE.elemGetAttr(requireKey(this), String(name)); }
  setAttribute(name, value) { BRIDGE.elemSetAttr(requireKey(this), String(name), String(value)); }
  removeAttribute(name) { BRIDGE.elemRemoveAttr(requireKey(this), String(name)); }
  hasAttribute(name) { return BRIDGE.elemHasAttr(requireKey(this), String(name)); }
  get children() { return BRIDGE.elemChildren(requireKey(this)).map(wrapDesc); }
  get firstElementChild() { return wrapDesc(BRIDGE.firstElementChild(requireKey(this))); }
  get lastElementChild() { return wrapDesc(BRIDGE.lastElementChild(requireKey(this))); }
  get nextElementSibling() { return wrapDesc(BRIDGE.nextElementSibling(requireKey(this))); }
  get previousElementSibling() { return wrapDesc(BRIDGE.previousElementSibling(requireKey(this))); }
  get childElementCount() { return this.children.length; }
  get innerHTML() { return BRIDGE.innerHtmlGet(requireKey(this)); }
  set innerHTML(v) { BRIDGE.innerHtmlSet(requireKey(this), v); }
  append(...nodes) { appendOrPrepend(this, nodes, false); }
  prepend(...nodes) { appendOrPrepend(this, nodes, true); }
  remove() { if (this.parentNode) this.parentNode.removeChild(this); }
  replaceWith(...nodes) {
    const parent = this.parentNode;
    if (!parent) return;
    const frag = globalThis.document.createDocumentFragment();
    for (const item of nodes) {
      const n = (item && item[NODE_KEY]) ? item : globalThis.document.createTextNode(String(item));
      frag.appendChild(n);
    }
    parent.replaceChild(frag, this);
  }
  matches(sel) { return BRIDGE.elemMatches(requireKey(this), String(sel)); }
  closest(sel) { return wrapDesc(BRIDGE.elemClosest(requireKey(this), String(sel))); }
  querySelector(sel) { return wrapDesc(BRIDGE.querySelector(requireKey(this), String(sel))); }
  querySelectorAll(sel) { return BRIDGE.querySelectorAll(requireKey(this), String(sel)).map(wrapDesc); }
  getElementsByTagName(tag) { return BRIDGE.getElementsByTagName(requireKey(this), String(tag)).map(wrapDesc); }
  getElementsByClassName(names) { return BRIDGE.getElementsByClassName(requireKey(this), String(names)).map(wrapDesc); }
}

class HTMLElement extends Element {}

class Document extends Node {
  get documentElement() { return wrapDesc(BRIDGE.docElement()); }
  get head() { return wrapDesc(BRIDGE.docHead()); }
  get body() { return wrapDesc(BRIDGE.docBody()); }
  get children() { return BRIDGE.elemChildren(requireKey(this)).map(wrapDesc); }
  get firstElementChild() { return this.documentElement; }
  get title() { return BRIDGE.docGetTitle(); }
  set title(v) { BRIDGE.docSetTitle(String(v)); }
  get URL() { return BRIDGE.docUrl(); }
  get documentURI() { return BRIDGE.docUrl(); }
  createElement(tag) { return wrapDesc(BRIDGE.createElement(String(tag))); }
  createTextNode(data = "") { return wrapDesc(BRIDGE.createTextNode(String(data))); }
  createComment(data = "") { return wrapDesc(BRIDGE.createComment(String(data))); }
  createDocumentFragment() { return wrapDesc(BRIDGE.createDocumentFragment()); }
  getElementById(id) { return wrapDesc(BRIDGE.getElementById(String(id))); }
  getElementsByTagName(tag) { return BRIDGE.getElementsByTagName(requireKey(this), String(tag)).map(wrapDesc); }
  getElementsByClassName(names) { return BRIDGE.getElementsByClassName(requireKey(this), String(names)).map(wrapDesc); }
  querySelector(sel) { return wrapDesc(BRIDGE.querySelector(requireKey(this), String(sel))); }
  querySelectorAll(sel) { return BRIDGE.querySelectorAll(requireKey(this), String(sel)).map(wrapDesc); }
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
  DOMTokenList,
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
