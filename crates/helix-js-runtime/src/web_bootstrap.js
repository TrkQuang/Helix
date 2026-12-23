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

// --- Event classes & EventTarget backed by helix-events ---
const WINDOW_KEY = "__window__";
const listenerCallbacks = new Map(); // idStr -> Function
const fnToListenerId = new WeakMap(); // Function -> idStr
const jsOnlyListeners = new WeakMap(); // non-DOM EventTarget -> Map<type, entry[]>

function getTargetKey(target) {
  if (target === globalThis) return WINDOW_KEY;
  if (target && target[NODE_KEY]) return target[NODE_KEY];
  return null;
}

class Event {
  constructor(type, init = {}) {
    if (type === undefined) throw new TypeError("Event constructor requires at least 1 argument");
    this.type = String(type);
    this.bubbles = Boolean(init && init.bubbles);
    this.cancelable = Boolean(init && init.cancelable);
    this.composed = Boolean(init && init.composed);
    this.target = null;
    this.currentTarget = null;
    this.eventPhase = 0;
    this.defaultPrevented = false;
    this.isTrusted = false;
    this.timeStamp = Date.now();
    this._stop = false;
    this._stopImm = false;
    this._inPassive = false;
    this._dispatching = false;
  }
  preventDefault() {
    if (this.cancelable && !this._inPassive) {
      this.defaultPrevented = true;
    }
  }
  stopPropagation() { this._stop = true; }
  stopImmediatePropagation() { this._stop = true; this._stopImm = true; }
}
Event.NONE = 0;
Event.CAPTURING_PHASE = 1;
Event.AT_TARGET = 2;
Event.BUBBLING_PHASE = 3;

class CustomEvent extends Event {
  constructor(type, init = {}) {
    super(type, init);
    this.detail = (init && "detail" in init) ? init.detail : null;
  }
}

class UIEvent extends Event {
  constructor(type, init = {}) {
    super(type, init);
    this.detail = (init && typeof init.detail === "number") ? init.detail : 0;
  }
}

class MouseEvent extends UIEvent {
  constructor(type, init = {}) {
    super(type, init);
    this.clientX = (init && Number(init.clientX)) || 0;
    this.clientY = (init && Number(init.clientY)) || 0;
    this.button = (init && Number(init.button)) || 0;
    this.ctrlKey = Boolean(init && init.ctrlKey);
    this.shiftKey = Boolean(init && init.shiftKey);
    this.altKey = Boolean(init && init.altKey);
    this.metaKey = Boolean(init && init.metaKey);
  }
}

class KeyboardEvent extends UIEvent {
  constructor(type, init = {}) {
    super(type, init);
    this.key = (init && init.key !== undefined) ? String(init.key) : "";
    this.code = (init && init.code !== undefined) ? String(init.code) : "";
    this.ctrlKey = Boolean(init && init.ctrlKey);
    this.shiftKey = Boolean(init && init.shiftKey);
    this.altKey = Boolean(init && init.altKey);
    this.metaKey = Boolean(init && init.metaKey);
  }
}

class InputEvent extends UIEvent {
  constructor(type, init = {}) {
    super(type, init);
    this.data = (init && init.data !== undefined && init.data !== null) ? String(init.data) : null;
  }
}

function normalizeListenerOptions(opt) {
  if (typeof opt === "boolean") {
    return { capture: opt, once: false, passive: false, signal: null };
  }
  if (!opt || typeof opt !== "object") {
    return { capture: false, once: false, passive: false, signal: null };
  }
  return {
    capture: Boolean(opt.capture),
    once: Boolean(opt.once),
    passive: Boolean(opt.passive),
    signal: opt.signal || null,
  };
}

function runListenersOnTarget(targetObj, tKey, ev, captureOnly, atTarget, errors) {
  const entries = tKey
    ? BRIDGE.evSnapshot(tKey, ev.type)
    : (() => {
        const m = jsOnlyListeners.get(targetObj);
        return m ? (m.get(ev.type) || []).slice() : [];
      })();
  ev.currentTarget = targetObj;
  for (const entry of entries) {
    if (!atTarget && entry.capture !== captureOnly) continue;
    const isActive = tKey
      ? BRIDGE.evIsActive(tKey, ev.type, entry.id, entry.capture)
      : (() => {
          const m = jsOnlyListeners.get(targetObj);
          const list = m ? m.get(ev.type) : null;
          return Boolean(list && list.some((e) => e.cb === entry.cb && e.capture === entry.capture));
        })();
    if (!isActive) continue;
    const cb = tKey ? listenerCallbacks.get(entry.id) : entry.cb;
    if (entry.once) {
      if (tKey) {
        BRIDGE.evRemove(tKey, ev.type, entry.id, entry.capture);
      } else {
        targetObj.removeEventListener(ev.type, entry.cb, entry.capture);
      }
    }
    if (typeof cb !== "function") continue;
    ev._inPassive = Boolean(entry.passive);
    try {
      cb.call(targetObj, ev);
    } catch (err) {
      errors.push(err && err.stack ? String(err.stack) : String(err));
    } finally {
      ev._inPassive = false;
    }
    if (ev._stopImm) break;
  }
}

class EventTarget {
  addEventListener(type, callback, options) {
    if (typeof callback !== "function") return;
    const evType = String(type);
    const opts = normalizeListenerOptions(options);
    if (opts.signal && opts.signal.aborted) return;
    const tKey = getTargetKey(this);
    if (tKey) {
      let id = fnToListenerId.get(callback);
      if (!id) {
        id = BRIDGE.evAllocId();
        fnToListenerId.set(callback, id);
        listenerCallbacks.set(id, callback);
      }
      BRIDGE.evAdd(tKey, evType, id, opts.capture, opts.once, opts.passive);
    } else {
      let m = jsOnlyListeners.get(this);
      if (!m) { m = new Map(); jsOnlyListeners.set(this, m); }
      let list = m.get(evType);
      if (!list) { list = []; m.set(evType, list); }
      if (!list.some((e) => e.cb === callback && e.capture === opts.capture)) {
        list.push({ cb: callback, capture: opts.capture, once: opts.once, passive: opts.passive });
      }
    }
    if (opts.signal && typeof opts.signal.addEventListener === "function") {
      opts.signal.addEventListener("abort", () => {
        this.removeEventListener(evType, callback, opts.capture);
      }, { once: true });
    }
  }
  removeEventListener(type, callback, options) {
    if (typeof callback !== "function") return;
    const evType = String(type);
    const capture = typeof options === "boolean" ? options : Boolean(options && options.capture);
    const tKey = getTargetKey(this);
    if (tKey) {
      const id = fnToListenerId.get(callback);
      if (!id) return;
      BRIDGE.evRemove(tKey, evType, id, capture);
    } else {
      const m = jsOnlyListeners.get(this);
      if (!m) return;
      const list = m.get(evType);
      if (!list) return;
      const idx = list.findIndex((e) => e.cb === callback && e.capture === capture);
      if (idx !== -1) list.splice(idx, 1);
    }
  }
  dispatchEvent(ev) {
    if (!(ev instanceof Event)) throw new TypeError("Parameter 1 is not of type Event");
    if (ev._dispatching) {
      const e = new Error("The event is already being dispatched.");
      e.name = "InvalidStateError";
      throw e;
    }
    return dispatchInternal(this, ev, []);
  }
}

function dispatchInternal(targetObj, ev, errors) {
  BRIDGE.evEnterDispatch();
  try {
    ev._dispatching = true;
    ev._stop = false;
    ev._stopImm = false;
    ev.target = targetObj;
    const tKey = getTargetKey(targetObj);
    const pathObjs = tKey
      ? BRIDGE.evPath(tKey).map((item) => item.window ? globalThis : wrapDesc(item))
      : [targetObj];
    const pathKeys = pathObjs.map((o) => getTargetKey(o));

    // 1. Capture phase (root down to parent)
    ev.eventPhase = Event.CAPTURING_PHASE;
    for (let i = pathObjs.length - 1; i >= 1; i--) {
      if (ev._stop) break;
      runListenersOnTarget(pathObjs[i], pathKeys[i], ev, true, false, errors);
    }
    // 2. Target phase
    if (!ev._stop) {
      ev.eventPhase = Event.AT_TARGET;
      runListenersOnTarget(pathObjs[0], pathKeys[0], ev, false, true, errors);
    }
    // 3. Bubble phase
    if (ev.bubbles && !ev._stop) {
      ev.eventPhase = Event.BUBBLING_PHASE;
      for (let i = 1; i < pathObjs.length; i++) {
        if (ev._stop) break;
        runListenersOnTarget(pathObjs[i], pathKeys[i], ev, false, false, errors);
      }
    }
    ev.eventPhase = Event.NONE;
    ev.currentTarget = null;
    ev._stop = false;
    ev._stopImm = false;
    ev._dispatching = false;
    return !ev.defaultPrevented;
  } finally {
    BRIDGE.evLeaveDispatch();
  }
}

function dispatchNativeEvent(targetDesc, init) {
  const targetObj = targetDesc && targetDesc.window
    ? globalThis
    : (targetDesc && targetDesc.key ? wrapDesc(targetDesc) : globalThis);
  let ev;
  switch (init.kind) {
    case "mouse": ev = new MouseEvent(init.type, init); break;
    case "keyboard": ev = new KeyboardEvent(init.type, init); break;
    case "input": ev = new InputEvent(init.type, init); break;
    default: ev = new Event(init.type, init); break;
  }
  ev.isTrusted = true;
  const errors = [];
  const allowDefault = dispatchInternal(targetObj, ev, errors);
  return { allowDefault, errors };
}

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
const styleDeclCache = new WeakMap();

class CSSStyleDeclaration {
  constructor(el, computed) {
    this._el = el;
    this._computed = computed;
  }
  get length() {
    return this._computed ? 0 : BRIDGE.styleList(requireKey(this._el)).length;
  }
  item(i) {
    if (this._computed) return "";
    const list = BRIDGE.styleList(requireKey(this._el));
    return (i >= 0 && i < list.length) ? list[i] : "";
  }
  get cssText() {
    return this._computed ? "" : BRIDGE.styleCssTextGet(requireKey(this._el));
  }
  set cssText(v) {
    if (!this._computed) BRIDGE.styleCssTextSet(requireKey(this._el), String(v));
  }
  getPropertyValue(prop) {
    const k = requireKey(this._el);
    return this._computed
      ? BRIDGE.computedGet(k, String(prop))
      : BRIDGE.styleGet(k, String(prop));
  }
  setProperty(prop, value, priority = "") {
    if (this._computed) throw new TypeError("Cannot modify computed style");
    BRIDGE.styleSet(requireKey(this._el), String(prop), String(value), String(priority));
  }
  removeProperty(prop) {
    if (this._computed) throw new TypeError("Cannot modify computed style");
    return BRIDGE.styleRemove(requireKey(this._el), String(prop));
  }
}

function makeStyleProxy(el, computed) {
  const decl = new CSSStyleDeclaration(el, computed);
  return new Proxy(decl, {
    get(target, prop, receiver) {
      if (typeof prop === "symbol" || prop in target) {
        const val = Reflect.get(target, prop, receiver);
        return typeof val === "function" ? val.bind(target) : val;
      }
      return target.getPropertyValue(prop);
    },
    set(target, prop, value) {
      if (typeof prop === "string" && !(prop in target)) {
        target.setProperty(prop, value);
        return true;
      }
      return Reflect.set(target, prop, value);
    },
  });
}

function getComputedStyle(el) {
  if (!el || !el[NODE_KEY]) {
    throw new TypeError("getComputedStyle: parameter 1 is not of type Element");
  }
  return makeStyleProxy(el, true);
}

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
  get style() {
    let st = styleDeclCache.get(this);
    if (!st) { st = makeStyleProxy(this, false); styleDeclCache.set(this, st); }
    return st;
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
  write(...args) { BRIDGE.docWrite(args.map((a) => String(a)).join("")); }
  writeln(...args) { BRIDGE.docWrite(args.map((a) => String(a)).join("") + "\n"); }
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

class Window extends EventTarget {}

class Location {
  get href() { return BRIDGE.locInfo().href; }
  set href(v) { BRIDGE.locNavigate("assign", String(v)); }
  get protocol() { return BRIDGE.locInfo().protocol; }
  get host() { return BRIDGE.locInfo().host; }
  get hostname() { return BRIDGE.locInfo().hostname; }
  get port() { return BRIDGE.locInfo().port; }
  get pathname() { return BRIDGE.locInfo().pathname; }
  get search() { return BRIDGE.locInfo().search; }
  get hash() { return BRIDGE.locInfo().hash; }
  get origin() { return BRIDGE.locInfo().origin; }
  assign(url) { BRIDGE.locNavigate("assign", String(url)); }
  replace(url) { BRIDGE.locNavigate("replace", String(url)); }
  reload() { BRIDGE.locReload(); }
  toString() { return this.href; }
}

class Navigator {
  get userAgent() { return BRIDGE.navInfo().userAgent; }
  get appName() { return BRIDGE.navInfo().appName; }
  get platform() { return BRIDGE.navInfo().platform; }
  get language() { return BRIDGE.navInfo().language; }
  get languages() { return Object.freeze(BRIDGE.navInfo().languages); }
  get onLine() { return BRIDGE.navInfo().onLine; }
  get cookieEnabled() { return BRIDGE.navInfo().cookieEnabled; }
}

const locationObj = Object.create(Location.prototype);
const navigatorObj = Object.create(Navigator.prototype);
const docObj = wrapDesc(BRIDGE.docRoot());

try {
  Object.setPrototypeOf(globalThis, Window.prototype);
} catch (_) {}

Object.defineProperties(globalThis, {
  window: { value: globalThis, enumerable: true, configurable: true },
  self: { value: globalThis, enumerable: true, configurable: true },
  location: { value: locationObj, enumerable: true, configurable: true },
  navigator: { value: navigatorObj, enumerable: true, configurable: true },
  innerWidth: { get() { return BRIDGE.winMetrics().innerWidth; }, enumerable: true, configurable: true },
  innerHeight: { get() { return BRIDGE.winMetrics().innerHeight; }, enumerable: true, configurable: true },
  devicePixelRatio: { get() { return BRIDGE.winMetrics().devicePixelRatio; }, enumerable: true, configurable: true },
});

// --- Timers & queueMicrotask ---
const timerCallbacks = new Map(); // idStr -> { fn, args, repeat }

function setTimeout(cb, delay = 0, ...args) {
  if (typeof cb !== "function") {
    throw new TypeError("setTimeout requires a callback function (string eval is blocked)");
  }
  const idStr = BRIDGE.timerSchedule(Number(delay) || 0, false);
  timerCallbacks.set(idStr, { fn: cb, args, repeat: false });
  return Number(idStr);
}

function setInterval(cb, delay = 0, ...args) {
  if (typeof cb !== "function") {
    throw new TypeError("setInterval requires a callback function (string eval is blocked)");
  }
  const idStr = BRIDGE.timerSchedule(Number(delay) || 0, true);
  timerCallbacks.set(idStr, { fn: cb, args, repeat: true });
  return Number(idStr);
}

function clearTimeout(id) {
  const n = Number(id) || 0;
  if (n <= 0) return;
  timerCallbacks.delete(String(n));
  BRIDGE.timerClear(String(n));
}

function clearInterval(id) {
  clearTimeout(id);
}

function queueMicrotask(cb) {
  if (typeof cb !== "function") {
    throw new TypeError("queueMicrotask requires a callback function");
  }
  Promise.resolve().then(() => cb());
}

function fireTimer(idStr, repeat) {
  const entry = timerCallbacks.get(idStr);
  if (!entry) return;
  if (!repeat) timerCallbacks.delete(idStr);
  entry.fn(...entry.args);
}

// --- MutationObserver ---
const observerCallbacks = new Map(); // idStr -> { cb, instance }

function convertMutationRecords(rawRecords) {
  return rawRecords.map((r) => ({
    type: r.type,
    target: wrapDesc(r.target),
    addedNodes: (r.addedNodes || []).map(wrapDesc),
    removedNodes: (r.removedNodes || []).map(wrapDesc),
    attributeName: r.attributeName,
    oldValue: r.oldValue,
  }));
}

class MutationObserver {
  constructor(callback) {
    if (typeof callback !== "function") {
      throw new TypeError("MutationObserver requires a callback function");
    }
    this._id = BRIDGE.moAlloc();
    observerCallbacks.set(this._id, { cb: callback, instance: this });
  }
  observe(target, options = {}) {
    BRIDGE.moObserve(this._id, requireKey(target), options);
  }
  disconnect() {
    BRIDGE.moDisconnect(this._id);
  }
  takeRecords() {
    return convertMutationRecords(BRIDGE.moTakeRecords(this._id));
  }
}

function deliverMutations(idStr, rawRecords) {
  const entry = observerCallbacks.get(idStr);
  if (!entry) return;
  entry.cb.call(entry.instance, convertMutationRecords(rawRecords), entry.instance);
}

// --- AbortController, AbortSignal, Headers, Request, Response, fetch ---
class AbortSignal extends EventTarget {
  constructor() {
    super();
    this.aborted = false;
    this.reason = undefined;
  }
  throwIfAborted() {
    if (this.aborted) throw this.reason;
  }
}

class AbortController {
  constructor() {
    this.signal = new AbortSignal();
  }
  abort(reason) {
    if (this.signal.aborted) return;
    this.signal.aborted = true;
    const err = reason !== undefined ? reason : (() => {
      const e = new Error("The operation was aborted.");
      e.name = "AbortError";
      return e;
    })();
    this.signal.reason = err;
    this.signal.dispatchEvent(new Event("abort"));
  }
}

function normalizeHeaderValue(v) {
  return String(v).replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, "");
}

class Headers {
  constructor(init) {
    this._map = new Map();
    if (init === null || typeof init === "number" || typeof init === "boolean" || typeof init === "string") {
      throw new TypeError("Failed to construct 'Headers': The provided value is not of type '(sequence<sequence<ByteString>> or record<ByteString, ByteString>)'");
    }
    if (init instanceof Headers) {
      for (const [k, v] of init.entries()) this.append(k, v);
    } else if (Array.isArray(init)) {
      for (const pair of init) if (pair && pair.length >= 2) this.append(pair[0], pair[1]);
    } else if (init && typeof init === "object") {
      for (const k of Object.keys(init)) this.append(k, init[k]);
    }
  }
  append(name, value) {
    const k = String(name).toLowerCase();
    const v = normalizeHeaderValue(value);
    if (this._map.has(k)) this._map.set(k, this._map.get(k) + ", " + v);
    else this._map.set(k, v);
  }
  set(name, value) { this._map.set(String(name).toLowerCase(), normalizeHeaderValue(value)); }
  get(name) {
    const k = String(name).toLowerCase();
    return this._map.has(k) ? this._map.get(k) : null;
  }
  has(name) { return this._map.has(String(name).toLowerCase()); }
  delete(name) { this._map.delete(String(name).toLowerCase()); }
  keys() { return this._map.keys(); }
  values() { return this._map.values(); }
  entries() { return this._map.entries(); }
  forEach(cb, thisArg) {
    for (const [k, v] of this._map) cb.call(thisArg, v, k, this);
  }
  [Symbol.iterator]() { return this._map.entries(); }
}

class Request {
  constructor(input, init = {}) {
    if (input instanceof Request) {
      this.url = input.url;
      this.method = (init.method || input.method || "GET").toUpperCase();
      this.headers = new Headers(init.headers || input.headers);
      this.body = init.body !== undefined ? init.body : input.body;
      this.credentials = init.credentials || input.credentials || "same-origin";
      this.signal = init.signal || input.signal || null;
    } else {
      this.url = String(input);
      this.method = (init.method || "GET").toUpperCase();
      this.headers = new Headers(init.headers);
      this.body = init.body !== undefined ? init.body : null;
      this.credentials = init.credentials || "same-origin";
      this.signal = init.signal || null;
    }
  }
}

class Response {
  constructor(body, init = {}) {
    this.url = init.url || "";
    this.status = init.status !== undefined ? Number(init.status) : 200;
    this.statusText = init.statusText !== undefined ? String(init.statusText) : "OK";
    this.ok = this.status >= 200 && this.status < 300;
    this.headers = new Headers(init.headers);
    this.bodyUsed = false;
    if (body instanceof ArrayBuffer) {
      this._bytes = new Uint8Array(body);
    } else if (typeof body === "string") {
      this._bytes = stringToUtf8Bytes(body);
    } else {
      this._bytes = new Uint8Array(0);
    }
  }
  _consume() {
    if (this.bodyUsed) return Promise.reject(new TypeError("Body has already been consumed."));
    this.bodyUsed = true;
    return null;
  }
  arrayBuffer() {
    const err = this._consume();
    if (err) return err;
    return Promise.resolve(this._bytes.buffer.slice(this._bytes.byteOffset, this._bytes.byteOffset + this._bytes.byteLength));
  }
  text() {
    const err = this._consume();
    if (err) return err;
    return Promise.resolve(utf8BytesToString(this._bytes));
  }
  json() {
    return this.text().then((t) => JSON.parse(t));
  }
}

function stringToUtf8Bytes(str) {
  const out = [];
  for (let i = 0; i < str.length; i++) {
    let code = str.charCodeAt(i);
    if (code < 0x80) out.push(code);
    else if (code < 0x800) out.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f));
    else if (code >= 0xd800 && code <= 0xdbff && i + 1 < str.length) {
      const next = str.charCodeAt(++i);
      code = 0x10000 + (((code & 0x3ff) << 10) | (next & 0x3ff));
      out.push(0xf0 | (code >> 18), 0x80 | ((code >> 12) & 0x3f), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
    } else out.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
  }
  return new Uint8Array(out);
}

function utf8BytesToString(bytes) {
  let out = "";
  let i = 0;
  while (i < bytes.length) {
    const b0 = bytes[i++];
    if (b0 < 0x80) out += String.fromCharCode(b0);
    else if ((b0 & 0xe0) === 0xc0) out += String.fromCharCode(((b0 & 0x1f) << 6) | (bytes[i++] & 0x3f));
    else if ((b0 & 0xf0) === 0xe0) out += String.fromCharCode(((b0 & 0x0f) << 12) | ((bytes[i++] & 0x3f) << 6) | (bytes[i++] & 0x3f));
    else {
      const cp = (((b0 & 0x07) << 18) | ((bytes[i++] & 0x3f) << 12) | ((bytes[i++] & 0x3f) << 6) | (bytes[i++] & 0x3f)) - 0x10000;
      out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
    }
  }
  return out;
}

const pendingFetches = new Map(); // fetchIdStr -> { resolve, reject }

function fetch(input, init = {}) {
  const req = input instanceof Request ? input : new Request(input, init);
  if (req.signal && req.signal.aborted) {
    const err = req.signal.reason || (() => {
      const e = new Error("The operation was aborted.");
      e.name = "AbortError";
      return e;
    })();
    return Promise.reject(err);
  }
  const headerPairs = Array.from(req.headers.entries());
  let fetchId;
  try {
    fetchId = BRIDGE.fetchStart(req.url, req.method, headerPairs, req.body, req.credentials);
  } catch (err) {
    return Promise.reject(err);
  }
  return new Promise((resolve, reject) => {
    pendingFetches.set(fetchId, { resolve, reject });
    if (req.signal && typeof req.signal.addEventListener === "function") {
      req.signal.addEventListener("abort", () => {
        if (pendingFetches.has(fetchId)) {
          pendingFetches.delete(fetchId);
          BRIDGE.fetchAbort(fetchId);
          const err = req.signal.reason || (() => {
            const e = new Error("The operation was aborted.");
            e.name = "AbortError";
            return e;
          })();
          reject(err);
        }
      }, { once: true });
    }
  });
}

function resolveFetch(idStr, payload) {
  const entry = pendingFetches.get(idStr);
  if (!entry) return;
  pendingFetches.delete(idStr);
  entry.resolve(new Response(payload.body, {
    url: payload.url,
    status: payload.status,
    statusText: payload.statusText,
    headers: payload.headers,
  }));
}

function rejectFetch(idStr, msg) {
  const entry = pendingFetches.get(idStr);
  if (!entry) return;
  pendingFetches.delete(idStr);
  entry.reject(new TypeError(String(msg)));
}

Object.assign(globalThis, {
  AbortSignal,
  AbortController,
  Headers,
  Request,
  Response,
  fetch,
  MutationObserver,
  setTimeout,
  clearTimeout,
  setInterval,
  clearInterval,
  queueMicrotask,
  CSSStyleDeclaration,
  getComputedStyle,
  Window,
  Location,
  Navigator,
  Event,
  CustomEvent,
  UIEvent,
  MouseEvent,
  KeyboardEvent,
  InputEvent,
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

const __origEval = globalThis.eval;
const __origFunction = globalThis.Function;
let __cspEvalAllowed = true;

function setCspEvalAllowed(allowed) {
  __cspEvalAllowed = Boolean(allowed);
  if (__cspEvalAllowed) {
    globalThis.eval = __origEval;
    globalThis.Function = __origFunction;
  } else {
    const blocked = function () {
      throw new EvalError("Refused to evaluate a string as JavaScript because 'unsafe-eval' is not an allowed source of script in the following Content Security Policy directive.");
    };
    globalThis.eval = blocked;
    globalThis.Function = blocked;
  }
}

return {
  wrapDesc,
  dispatchNativeEvent,
  fireTimer,
  deliverMutations,
  resolveFetch,
  rejectFetch,
  setCspEvalAllowed,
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
