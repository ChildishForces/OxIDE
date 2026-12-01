// The HTTP Client's script API, as IntelliJ's documents it
// (http-client-reference, http-response-reference,
// javascript-api-supported-by-http-client, http-client-crypto-api-reference).
// Evaluated once per run with the host's state; gives back a function
// that reads what the scripts left. Natives are on `__oxide` (natives.rs).
(function (state) {
  "use strict";
  const host = globalThis.__oxide;
  delete globalThis.__oxide;
  const isPre = state.kind === "pre";
  const EXIT = Object.freeze({ __oxideExit: true });
  const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);

  // ---- Bytes and text ----------------------------------------------------

  const HEX = "0123456789abcdef";
  function toHex(bytes) {
    let s = "";
    for (const b of bytes) s += HEX[(b >> 4) & 15] + HEX[b & 15];
    return s;
  }
  function fromHex(h) {
    h = String(h).replace(/\s+/g, "");
    const out = new Uint8Array(h.length >> 1);
    for (let i = 0; i < out.length; i++) out[i] = parseInt(h.slice(i * 2, i * 2 + 2), 16);
    return out;
  }
  function utf8(str) {
    const out = [];
    for (const ch of String(str)) {
      let c = ch.codePointAt(0);
      if (c < 0x80) out.push(c);
      else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
      else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    }
    return new Uint8Array(out);
  }
  function fromUtf8(bytes) {
    let s = "";
    for (let i = 0; i < bytes.length; ) {
      const b = bytes[i];
      let c, n;
      if (b < 0x80) { c = b; n = 1; }
      else if (b >= 0xf0) { c = ((b & 7) << 18) | ((bytes[i + 1] & 63) << 12) | ((bytes[i + 2] & 63) << 6) | (bytes[i + 3] & 63); n = 4; }
      else if (b >= 0xe0) { c = ((b & 15) << 12) | ((bytes[i + 1] & 63) << 6) | (bytes[i + 2] & 63); n = 3; }
      else if (b >= 0xc0) { c = ((b & 31) << 6) | (bytes[i + 1] & 63); n = 2; }
      else { c = 0xfffd; n = 1; }
      s += String.fromCodePoint(c);
      i += n;
    }
    return s;
  }
  function latin1(str) {
    const out = new Uint8Array(str.length);
    for (let i = 0; i < str.length; i++) out[i] = str.charCodeAt(i) & 255;
    return out;
  }
  function textBytes(text, encoding) {
    const e = String(encoding || "UTF8").toUpperCase().replace(/[-_]/g, "");
    if (e === "UTF8") return utf8(text);
    if (e === "ISO88591" || e === "LATIN1" || e === "ASCII" || e === "USASCII") return latin1(String(text));
    if (e === "UTF16" || e === "UTF16LE") {
      const s = String(text), out = new Uint8Array(s.length * 2);
      for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); out[2 * i] = c & 255; out[2 * i + 1] = c >> 8; }
      return out;
    }
    throw new TypeError("Unknown text encoding " + encoding);
  }
  // Bytes from what WebCrypto takes: an ArrayBuffer, a typed array, a
  // DataView, an array of numbers, or (ours) a string as UTF-8.
  function bytesOf(data) {
    if (data == null) return new Uint8Array(0);
    if (typeof data === "string") return utf8(data);
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    if (Array.isArray(data)) return new Uint8Array(data);
    throw new TypeError("Expected bytes (an ArrayBuffer, a typed array or a string)");
  }
  const buffer = hex => fromHex(hex).buffer;
  const b64 = (bytes, urlSafe) => host.b64encode(toHex(bytes), !!urlSafe);
  const unb64 = s => fromHex(host.b64decode(String(s)));

  // ---- Output ------------------------------------------------------------

  function show(v) {
    if (typeof v === "string") return v;
    if (v === undefined) return "undefined";
    if (v === null) return "null";
    if (v instanceof Error) return String(v);
    if (v instanceof DomNode) return serialize(v);
    if (typeof v === "function") return String(v);
    if (typeof v === "object") {
      try { return JSON.stringify(v, null, 2); } catch (e) { return String(v); }
    }
    return String(v);
  }
  const log = (...args) => host.emit(JSON.stringify({ log: args.map(show).join(" ") }));
  globalThis.console = Object.freeze({ log, info: log, warn: log, error: log, debug: log, trace: log });

  // ---- client ------------------------------------------------------------

  const globals = new Map(Object.entries(state.globals || {}));
  const globalHeaders = new Map(state.globalHeaders || []);
  const variables = new Map(Object.entries(state.variables || {}));
  const environment = state.environment || {};

  class AssertionError extends Error {
    constructor(message) { super(message); this.name = "AssertionError"; }
  }

  const client = {
    global: Object.freeze({
      set(name, value) { globals.set(String(name), value); },
      get(name) { const v = globals.get(String(name)); return v === undefined ? null : v; },
      isEmpty() { return globals.size === 0; },
      clear(name) { globals.delete(String(name)); },
      clearAll() { globals.clear(); },
      headers: Object.freeze({
        set(name, value) {
          if (value === null || value === undefined) globalHeaders.delete(String(name));
          else globalHeaders.set(String(name), String(value));
        },
        clear(name) { globalHeaders.delete(String(name)); },
      }),
    }),
    test(name, fn) {
      const at = JSON.parse(host.caller());
      let error = null;
      try {
        if (typeof fn !== "function") throw new TypeError("client.test needs a function");
        fn();
      } catch (e) {
        if (e === EXIT) throw e;
        error = JSON.parse(host.describe(e));
      }
      host.emit(JSON.stringify({
        test: {
          name: String(name), passed: !error,
          message: error ? error.message : null,
          path: at ? at[0] : null, line: at ? at[1] : null,
          failPath: error ? error.path : null, failLine: error ? error.line : null,
        },
      }));
    },
    assert(condition, message) {
      if (!condition) throw new AssertionError(message === undefined ? "Assertion failed" : String(message));
    },
    log,
    exit() { throw EXIT; },
  };

  // ---- request -----------------------------------------------------------

  // A text read as IntelliJ's API reads it, both ways it's documented:
  // `request.url()` (the text in a handler; an object with getRaw() and
  // tryGetSubstituted() in a pre-request script) and
  // `request.url.getRaw()`.
  function readable(raw, substituted) {
    const parts = {
      getRaw: () => raw,
      tryGetSubstituted: () => substituted,
      toString: () => (substituted == null ? "" : String(substituted)),
    };
    const f = function () { return isPre ? parts : substituted; };
    Object.assign(f, parts);
    return Object.freeze(f);
  }
  // A list that's an array (`all.forEach`, `all[0]`) and also callable
  // (`all()`), as the docs write it both ways.
  function listing(items) {
    const f = function () { return items.slice(); };
    items.forEach((x, i) => { f[i] = x; });
    Object.defineProperty(f, "length", { value: items.length });
    for (const m of ["forEach", "map", "filter", "find", "some", "every", "reduce", "slice", "indexOf", "includes", "join"])
      f[m] = (...a) => items[m](...a);
    f[Symbol.iterator] = () => items[Symbol.iterator]();
    return Object.freeze(f);
  }
  const R = state.request || {};
  const headerList = (R.headers || []).map(h => Object.freeze({
    name: h.name,
    getRawValue: () => h.raw,
    tryGetSubstitutedValue: () => h.value,
    value: () => h.value,
    toString: () => `${h.name}: ${h.value}`,
  }));
  const request = Object.freeze({
    method: R.method || "GET",
    url: readable(R.urlRaw, R.url),
    body: readable(R.bodyRaw == null ? null : R.bodyRaw, R.body == null ? null : R.body),
    headers: Object.freeze({
      all: listing(headerList),
      findByName(name) {
        const n = String(name).toLowerCase();
        return headerList.find(h => h.name.toLowerCase() === n) || null;
      },
    }),
    environment: Object.freeze({
      get(name) { return own(environment, name) ? environment[name] : null; },
    }),
    variables: Object.freeze({
      get(name) { const v = variables.get(String(name)); return v === undefined ? null : v; },
      set(name, value) { variables.set(String(name), value); },
    }),
    iteration() { return state.iteration || 0; },
    templateValue(i) {
      const t = state.templateValues || [];
      return i >= 0 && i < t.length ? t[i] : null;
    },
  });
  client.variables = Object.freeze({ global: client.global, request: request.variables, environment: request.environment });

  // ---- DOM (javascript-api-supported-by-http-client: partial) ----------------

  class DomNode {
    constructor(type, name, doc) {
      this.nodeType = type;
      this.nodeName = name;
      this.ownerDocument = doc || null;
      this.parentNode = null;
      this.childNodes = [];
    }
    get firstChild() { return this.childNodes[0] || null; }
    get lastChild() { return this.childNodes[this.childNodes.length - 1] || null; }
    get nextSibling() {
      const p = this.parentNode; if (!p) return null;
      return p.childNodes[p.childNodes.indexOf(this) + 1] || null;
    }
    get previousSibling() {
      const p = this.parentNode; if (!p) return null;
      const i = p.childNodes.indexOf(this);
      return i > 0 ? p.childNodes[i - 1] : null;
    }
    get parentElement() { return this.parentNode instanceof DomElement ? this.parentNode : null; }
    get nodeValue() { return this.data === undefined ? null : this.data; }
    get textContent() {
      if (this.data !== undefined) return this.data;
      return this.childNodes.filter(c => c.nodeType !== 8).map(c => c.textContent).join("");
    }
    set textContent(t) {
      if (this.data !== undefined) { this.data = String(t); return; }
      this.childNodes.forEach(c => { c.parentNode = null; });
      this.childNodes = [];
      if (t !== "" && t != null) this.appendChild(new DomText(String(t), this.ownerDocument));
    }
    hasChildNodes() { return this.childNodes.length > 0; }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      if (c.parentNode) c.parentNode.removeChild(c);
      const i = ref ? this.childNodes.indexOf(ref) : -1;
      if (ref && i < 0) throw new Error("NotFoundError: the reference isn't a child");
      if (i < 0) this.childNodes.push(c); else this.childNodes.splice(i, 0, c);
      c.parentNode = this;
      return c;
    }
    removeChild(c) {
      const i = this.childNodes.indexOf(c);
      if (i < 0) throw new Error("NotFoundError: not a child");
      this.childNodes.splice(i, 1);
      c.parentNode = null;
      return c;
    }
    replaceChild(n, old) {
      const i = this.childNodes.indexOf(old);
      if (i < 0) throw new Error("NotFoundError: not a child");
      if (n.parentNode) n.parentNode.removeChild(n);
      this.childNodes[this.childNodes.indexOf(old)] = n;
      n.parentNode = this; old.parentNode = null;
      return old;
    }
    cloneNode(deep) {
      let c;
      if (this instanceof DomElement) {
        c = new DomElement(this.tagName, this.ownerDocument);
        c._attrs = this._attrs.map(a => [a[0], a[1]]);
      } else if (this instanceof DomDocument) {
        c = new DomDocument();
      } else {
        c = new this.constructor(this.data, this.ownerDocument);
      }
      if (deep) this.childNodes.forEach(x => c.appendChild(x.cloneNode(true)));
      return c;
    }
    _each(f) { for (const c of this.childNodes) { if (c instanceof DomElement) { f(c); c._each(f); } } }
    getElementsByTagName(name) {
      const out = [], all = name === "*";
      this._each(e => { if (all || e.tagName === name || e.localName === name) out.push(e); });
      return out;
    }
    getElementsByClassName(names) {
      const want = String(names).split(/\s+/).filter(Boolean), out = [];
      this._each(e => { const has = e.className.split(/\s+/); if (want.every(w => has.includes(w))) out.push(e); });
      return out;
    }
    getElementsByName(name) {
      const out = [];
      this._each(e => { if (e.getAttribute("name") === name) out.push(e); });
      return out;
    }
    getElementById(id) {
      let found = null;
      this._each(e => { if (!found && e.getAttribute("id") === id) found = e; });
      return found;
    }
    toString() { return serialize(this); }
  }
  class DomElement extends DomNode {
    constructor(name, doc) { super(1, name, doc); this.tagName = name; this._attrs = []; }
    get localName() { const i = this.tagName.indexOf(":"); return i < 0 ? this.tagName : this.tagName.slice(i + 1); }
    get attributes() { return this._attrs.map(([name, value]) => ({ name, value, nodeName: name, nodeValue: value })); }
    getAttribute(n) { const a = this._attrs.find(x => x[0] === n); return a ? a[1] : null; }
    hasAttribute(n) { return this._attrs.some(x => x[0] === n); }
    setAttribute(n, v) { const a = this._attrs.find(x => x[0] === n); if (a) a[1] = String(v); else this._attrs.push([String(n), String(v)]); }
    removeAttribute(n) { this._attrs = this._attrs.filter(x => x[0] !== n); }
    get id() { return this.getAttribute("id") || ""; }
    set id(v) { this.setAttribute("id", v); }
    get className() { return this.getAttribute("class") || ""; }
    set className(v) { this.setAttribute("class", v); }
    get children() { return this.childNodes.filter(c => c instanceof DomElement); }
    get innerHTML() { return this.childNodes.map(serialize).join(""); }
    get outerHTML() { return serialize(this); }
  }
  class DomText extends DomNode {
    constructor(text, doc) { super(3, "#text", doc); this.data = String(text); }
  }
  class DomComment extends DomNode {
    constructor(text, doc) { super(8, "#comment", doc); this.data = String(text); }
  }
  class DomCData extends DomNode {
    constructor(text, doc) { super(4, "#cdata-section", doc); this.data = String(text); }
  }
  class DomDocument extends DomNode {
    constructor() { super(9, "#document", null); }
    get documentElement() { return this.childNodes.find(c => c instanceof DomElement) || null; }
    get body() { return this.getElementsByTagName("body")[0] || null; }
    get head() { return this.getElementsByTagName("head")[0] || null; }
    get title() { const t = this.getElementsByTagName("title")[0]; return t ? t.textContent : ""; }
    createElement(name) { return new DomElement(String(name), this); }
    createTextNode(t) { return new DomText(t, this); }
    createComment(t) { return new DomComment(t, this); }
  }
  function build(tree, parent, doc) {
    for (const n of tree.children || []) {
      let node;
      if (n.type === "element") {
        node = new DomElement(n.name, doc);
        node._attrs = n.attrs.map(a => [a[0], a[1]]);
        build(n, node, doc);
      } else if (n.type === "text") node = new DomText(n.value, doc);
      else if (n.type === "comment") node = new DomComment(n.value, doc);
      else node = new DomCData(n.value, doc);
      parent.appendChild(node);
    }
  }
  function parseDocument(text, html) {
    const doc = new DomDocument();
    build(JSON.parse(host.parseMarkup(String(text), !!html)), doc, doc);
    return doc;
  }
  const esc = (s, attr) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(attr ? /"/g : /$^/, "&quot;");
  function serialize(n) {
    switch (n.nodeType) {
      case 9: return n.childNodes.map(serialize).join("");
      case 3: return esc(n.data);
      case 4: return "<![CDATA[" + n.data + "]]>";
      case 8: return "<!--" + n.data + "-->";
      default: {
        const attrs = n._attrs.map(([k, v]) => ` ${k}="${esc(v, true)}"`).join("");
        if (!n.childNodes.length) return `<${n.tagName}${attrs}/>`;
        return `<${n.tagName}${attrs}>${n.childNodes.map(serialize).join("")}</${n.tagName}>`;
      }
    }
  }
  globalThis.DOMParser = class DOMParser {
    parseFromString(source, mimeType) {
      const m = String(mimeType || "application/xml").toLowerCase();
      return parseDocument(source, m.includes("html"));
    }
  };
  globalThis.XMLSerializer = class XMLSerializer {
    serializeToString(node) { return serialize(node); }
  };
  globalThis.Node = DomNode;
  globalThis.Element = DomElement;
  globalThis.Document = DomDocument;
  globalThis.Text = DomText;

  // ---- jsonPath, xpath ----------------------------------------------------

  globalThis.jsonPath = function jsonPath(obj, expression) {
    const doc = typeof obj === "string" ? obj : JSON.stringify(obj === undefined ? null : obj);
    const r = host.jsonPath(doc, String(expression));
    return r === undefined ? undefined : JSON.parse(r);
  };
  globalThis.xpath = function xpath(xml, expression) {
    const text = xml instanceof DomNode ? serialize(xml) : String(xml);
    return JSON.parse(host.xpath(text, String(expression)));
  };

  // ---- URLSearchParams, btoa, atob --------------------------------------------

  const formEncode = s => encodeURIComponent(s).replace(/%20/g, "+").replace(/[!'()~]/g, c => "%" + c.charCodeAt(0).toString(16).toUpperCase());
  const formDecode = s => { try { return decodeURIComponent(s.replace(/\+/g, " ")); } catch (e) { return s; } };
  globalThis.URLSearchParams = class URLSearchParams {
    constructor(init) {
      this._list = [];
      if (init == null) return;
      if (typeof init === "string") {
        for (const part of init.replace(/^\?/, "").split("&")) {
          if (!part) continue;
          const i = part.indexOf("=");
          this._list.push(i < 0 ? [formDecode(part), ""] : [formDecode(part.slice(0, i)), formDecode(part.slice(i + 1))]);
        }
      } else if (init instanceof URLSearchParams) {
        this._list = init._list.map(p => [p[0], p[1]]);
      } else if (typeof init[Symbol.iterator] === "function") {
        for (const p of init) {
          const a = Array.from(p);
          if (a.length !== 2) throw new TypeError("Each pair needs a name and a value");
          this._list.push([String(a[0]), String(a[1])]);
        }
      } else {
        for (const k of Object.keys(init)) this._list.push([k, String(init[k])]);
      }
    }
    get size() { return this._list.length; }
    append(k, v) { this._list.push([String(k), String(v)]); }
    delete(k, v) { this._list = this._list.filter(p => !(p[0] === String(k) && (v === undefined || p[1] === String(v)))); }
    get(k) { const p = this._list.find(p => p[0] === String(k)); return p ? p[1] : null; }
    getAll(k) { return this._list.filter(p => p[0] === String(k)).map(p => p[1]); }
    has(k, v) { return this._list.some(p => p[0] === String(k) && (v === undefined || p[1] === String(v))); }
    set(k, v) {
      const key = String(k), i = this._list.findIndex(p => p[0] === key);
      if (i < 0) { this._list.push([key, String(v)]); return; }
      this._list[i][1] = String(v);
      this._list = this._list.filter((p, j) => j <= i || p[0] !== key);
    }
    sort() { this._list.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); }
    forEach(f, self) { this._list.forEach(p => f.call(self, p[1], p[0], this)); }
    keys() { return this._list.map(p => p[0])[Symbol.iterator](); }
    values() { return this._list.map(p => p[1])[Symbol.iterator](); }
    entries() { return this._list.map(p => [p[0], p[1]])[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this._list.map(p => formEncode(p[0]) + "=" + formEncode(p[1])).join("&"); }
  };
  globalThis.btoa = function btoa(s) {
    s = String(s);
    for (let i = 0; i < s.length; i++)
      if (s.charCodeAt(i) > 255) throw new Error("InvalidCharacterError: btoa takes characters in the Latin-1 range");
    return b64(latin1(s));
  };
  globalThis.atob = function atob(s) {
    const bytes = unb64(s);
    let out = "";
    for (const b of bytes) out += String.fromCharCode(b);
    return out;
  };
  globalThis.window = globalThis;

  // ---- crypto ------------------------------------------------------------

  function digested(hex) {
    return Object.freeze({
      toHex: () => hex,
      toBase64: urlSafe => host.b64encode(hex, !!urlSafe),
    });
  }
  function hasher(alg, keyed) {
    const parts = [];
    let secret = "";
    const b = {
      updateWithText(text, encoding) { parts.push(textBytes(text, encoding)); return b; },
      updateWithHex(hex) { parts.push(fromHex(hex)); return b; },
      updateWithBase64(s, urlSafe) { parts.push(unb64(s)); return b; },
      digest() {
        const all = parts.map(toHex).join("");
        return digested(keyed ? host.hmac(alg, secret, all) : host.digest(alg, all));
      },
    };
    if (keyed) {
      b.withTextSecret = (text, encoding) => { secret = toHex(textBytes(text, encoding)); return b; };
      b.withHexSecret = hex => { secret = String(hex); return b; };
      b.withBase64Secret = (s, urlSafe) => { secret = toHex(unb64(s)); return b; };
    }
    return b;
  }
  const family = keyed => ({
    md5: () => hasher("MD5", keyed),
    sha1: () => hasher("SHA-1", keyed),
    sha224: () => hasher("SHA-224", keyed),
    sha256: () => hasher("SHA-256", keyed),
    sha384: () => hasher("SHA-384", keyed),
    sha512: () => hasher("SHA-512", keyed),
    sha3: bits => hasher("SHA3-" + String(bits || 256), keyed),
  });

  class CryptoKey {
    constructor(type, algorithm, extractable, usages, material) {
      this.type = type;
      this.algorithm = algorithm;
      this.extractable = !!extractable;
      this.usages = Array.from(usages || []);
      Object.defineProperty(this, "_m", { value: material });
    }
  }
  const algOf = a => (typeof a === "string" ? { name: a } : Object.assign({}, a));
  const hashName = h => (h == null ? undefined : typeof h === "string" ? h : h.name);
  function keyAlgorithm(alg) {
    const a = algOf(alg);
    if (a.hash !== undefined) a.hash = { name: hashName(a.hash) };
    if (Array.isArray(a.publicExponent) || ArrayBuffer.isView(a.publicExponent)) a.publicExponent = Array.from(a.publicExponent);
    return a;
  }
  // What the natives take: the algorithm as JSON, its hash a name.
  const algJson = a => {
    const o = algOf(a);
    if (o.hash !== undefined) o.hash = hashName(o.hash);
    if (o.publicExponent !== undefined) o.publicExponent = Array.from(o.publicExponent);
    if (o.label !== undefined) o.label = fromUtf8(bytesOf(o.label));
    return JSON.stringify(o);
  };
  const isRsa = n => /^RSA/i.test(n);
  const subtle = Object.freeze({
    digest(alg, data) { return buffer(host.digest(algOf(alg).name, toHex(bytesOf(data)))); },
    generateKey(algorithm, extractable, usages) {
      const a = keyAlgorithm(algorithm);
      if (/^HMAC$/i.test(a.name)) {
        const len = (a.length || 512) >> 3;
        return new CryptoKey("secret", a, extractable, usages, { raw: host.random(len) });
      }
      if (!isRsa(a.name) && !/^ECDSA$/i.test(a.name)) throw new Error("NotSupportedError: " + a.name);
      const k = JSON.parse(host.generate(algJson(a)));
      return {
        privateKey: new CryptoKey("private", a, extractable, usages.filter(u => u === "sign" || u === "decrypt" || u === "unwrapKey"), { der: k.private, kind: "pkcs8" }),
        publicKey: new CryptoKey("public", a, true, usages.filter(u => u === "verify" || u === "encrypt" || u === "wrapKey"), { der: k.public, kind: "spki" }),
      };
    },
    importKey(format, keyData, algorithm, extractable, usages) {
      const a = keyAlgorithm(algorithm);
      if (format === "raw" && /^HMAC$/i.test(a.name))
        return new CryptoKey("secret", a, extractable, usages, { raw: toHex(bytesOf(keyData)) });
      let kind, der;
      if (format === "jwk") {
        const r = JSON.parse(host.jwkToDer(JSON.stringify(keyData)));
        kind = r.kind; der = r.der;
        if (keyData.crv && !a.namedCurve) a.namedCurve = keyData.crv;
      } else if (typeof keyData === "string" && keyData.includes("-----BEGIN")) {
        const r = JSON.parse(host.pemToDer(keyData));
        kind = r.kind; der = r.der;
      } else if (format === "pkcs8" || format === "spki") {
        kind = format; der = toHex(bytesOf(keyData));
      } else {
        throw new Error("NotSupportedError: key format " + format);
      }
      return new CryptoKey(kind === "pkcs8" ? "private" : "public", a, extractable, usages, { der, kind });
    },
    exportKey(format, key) {
      if (!key.extractable) throw new Error("InvalidAccessError: the key isn't extractable");
      if (key.type === "secret") {
        if (format === "raw") return buffer(key._m.raw);
        if (format === "jwk") return { kty: "oct", k: host.b64encode(key._m.raw, true) };
        throw new Error("NotSupportedError: " + format);
      }
      if (format === "jwk") return JSON.parse(host.derToJwk(key._m.kind, key._m.der, algJson(key.algorithm)));
      if (format !== key._m.kind) throw new Error(`InvalidAccessError: a ${key.type} key exports as ${key._m.kind}`);
      return buffer(key._m.der);
    },
    sign(algorithm, key, data) {
      const a = algOf(algorithm);
      if (key.type === "secret") return buffer(host.hmac(hashName(key.algorithm.hash) || "SHA-256", key._m.raw, toHex(bytesOf(data))));
      if (key.type !== "private") throw new Error("InvalidAccessError: signing needs a private key");
      return buffer(host.sign(algJson(a), algJson(key.algorithm), key._m.der, toHex(bytesOf(data))));
    },
    verify(algorithm, key, signature, data) {
      const a = algOf(algorithm);
      if (key.type === "secret") {
        const want = host.hmac(hashName(key.algorithm.hash) || "SHA-256", key._m.raw, toHex(bytesOf(data)));
        return want === toHex(bytesOf(signature));
      }
      if (key.type !== "public") throw new Error("InvalidAccessError: verifying needs a public key");
      return host.verify(algJson(a), algJson(key.algorithm), key._m.der, toHex(bytesOf(signature)), toHex(bytesOf(data)));
    },
    encrypt(algorithm, key, data) {
      if (key.type !== "public") throw new Error("InvalidAccessError: RSA-OAEP encrypts with a public key");
      return buffer(host.encrypt(algJson(algorithm), algJson(key.algorithm), key._m.der, toHex(bytesOf(data))));
    },
    decrypt(algorithm, key, data) {
      if (key.type !== "private") throw new Error("InvalidAccessError: RSA-OAEP decrypts with a private key");
      return buffer(host.decrypt(algJson(algorithm), algJson(key.algorithm), key._m.der, toHex(bytesOf(data))));
    },
  });
  const crypto = Object.assign(family(false), {
    hmac: Object.freeze(family(true)),
    subtle,
    getRandomValues(array) {
      const bytes = fromHex(host.random(array.byteLength));
      new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(bytes);
      return array;
    },
    randomUUID() {
      const b = fromHex(host.random(16));
      b[6] = (b[6] & 15) | 64; b[8] = (b[8] & 63) | 128;
      const h = toHex(b);
      return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
    },
  });
  globalThis.crypto = Object.freeze(crypto);
  globalThis.CryptoKey = CryptoKey;

  // ---- jwt -----------------------------------------------------------------

  const b64json = o => b64(utf8(JSON.stringify(o)), true);
  const unb64json = s => JSON.parse(fromUtf8(unb64(s)));
  const span = v => {
    if (typeof v === "number") return v;
    const m = /^\s*(-?\d+(?:\.\d+)?)\s*(ms|s|sec|m|min|h|hr|d|day|days|w|y)?s?\s*$/i.exec(String(v));
    if (!m) throw new Error(`"${v}" isn't a time span`);
    const n = parseFloat(m[1]), u = (m[2] || "s").toLowerCase();
    const f = { ms: 0.001, s: 1, sec: 1, m: 60, min: 60, h: 3600, hr: 3600, d: 86400, day: 86400, days: 86400, w: 604800, y: 31557600 }[u];
    return Math.floor(n * f);
  };
  function jwtKey(key, alg, wantPrivate) {
    const family = alg.slice(0, 2);
    if (family === "HS") {
      if (key instanceof CryptoKey) return { secret: key._m.raw };
      return { secret: toHex(typeof key === "string" ? utf8(key) : bytesOf(key)) };
    }
    let k = key;
    if (typeof key === "string") {
      const r = JSON.parse(host.pemToDer(key));
      k = { _m: { der: r.der, kind: r.kind }, algorithm: r.alg, type: r.kind === "pkcs8" ? "private" : "public" };
    } else if (!(key instanceof CryptoKey) && key && key.kty) {
      const r = JSON.parse(host.jwkToDer(JSON.stringify(key)));
      k = { _m: { der: r.der, kind: r.kind }, algorithm: JSON.parse(host.keyKind(r.kind, r.der)), type: r.kind === "pkcs8" ? "private" : "public" };
    }
    if (wantPrivate && k.type !== "private") throw new Error("JsonWebTokenError: signing with " + alg + " needs a private key");
    return k;
  }
  function jwtAlg(alg) {
    const bits = alg.slice(2);
    const hash = "SHA-" + bits;
    switch (alg.slice(0, 2)) {
      case "HS": return { hash };
      case "RS": return { name: "RSASSA-PKCS1-v1_5", hash };
      case "PS": return { name: "RSA-PSS", hash, saltLength: parseInt(bits, 10) / 8 };
      case "ES": return { name: "ECDSA", hash };
    }
    throw new Error("JsonWebTokenError: unknown algorithm " + alg);
  }
  const ES_CURVES = { ES256: "P-256", ES384: "P-384", ES512: "P-521" };
  function jwtSign(input, key, alg) {
    const a = jwtAlg(alg);
    const k = jwtKey(key, alg, true);
    if (k.secret !== undefined) return fromHex(host.hmac(a.hash, k.secret, toHex(utf8(input))));
    const keyAlg = Object.assign({}, k.algorithm, { hash: a.hash });
    if (alg.startsWith("ES")) keyAlg.namedCurve = keyAlg.namedCurve || ES_CURVES[alg];
    return fromHex(host.sign(JSON.stringify(a.name ? a : keyAlg), JSON.stringify(keyAlg), k._m.der, toHex(utf8(input))));
  }
  const jwt = Object.freeze({
    sign(payload, key, options) {
      const o = options || {};
      const alg = o.algorithm || "HS256";
      const now = Math.floor(Date.now() / 1000);
      const body = typeof payload === "string" ? payload : Object.assign({}, payload);
      if (typeof body === "object") {
        if (!o.noTimestamp && body.iat === undefined) body.iat = now;
        if (o.expiresIn !== undefined) body.exp = now + span(o.expiresIn);
        if (o.notBefore !== undefined) body.nbf = now + span(o.notBefore);
        if (o.audience !== undefined) body.aud = o.audience;
        if (o.issuer !== undefined) body.iss = o.issuer;
        if (o.subject !== undefined) body.sub = o.subject;
        if (o.jwtid !== undefined) body.jti = o.jwtid;
      }
      const header = Object.assign({ alg, typ: "JWT" }, o.keyid ? { kid: o.keyid } : {}, o.header || {});
      const input = b64json(header) + "." + (typeof body === "string" ? b64(utf8(body), true) : b64json(body));
      return input + "." + b64(jwtSign(input, key, alg), true);
    },
    decode(token, options) {
      const parts = String(token).split(".");
      if (parts.length !== 3) return null;
      let payload;
      try { payload = unb64json(parts[1]); } catch (e) { payload = fromUtf8(unb64(parts[1])); }
      if (options && options.complete) return { header: unb64json(parts[0]), payload, signature: parts[2] };
      return payload;
    },
    verify(token, key, options) {
      const o = options || {};
      const parts = String(token).split(".");
      if (parts.length !== 3) throw new Error("JsonWebTokenError: jwt malformed");
      const header = unb64json(parts[0]);
      const alg = header.alg;
      const allowed = o.algorithms || (o.algorithm ? [o.algorithm] : null);
      if (allowed && !allowed.includes(alg)) throw new Error("JsonWebTokenError: invalid algorithm");
      if (alg === "none") throw new Error("JsonWebTokenError: jwt signature is required");
      const input = parts[0] + "." + parts[1];
      const sig = unb64(parts[2]);
      const a = jwtAlg(alg);
      const k = jwtKey(key, alg, false);
      let ok;
      if (k.secret !== undefined) ok = host.hmac(a.hash, k.secret, toHex(utf8(input))) === toHex(sig);
      else {
        let pub = k;
        if (k.type === "private") throw new Error("JsonWebTokenError: verifying needs a public key or a secret");
        const keyAlg = Object.assign({}, pub.algorithm, { hash: a.hash });
        if (alg.startsWith("ES")) keyAlg.namedCurve = keyAlg.namedCurve || ES_CURVES[alg];
        ok = host.verify(JSON.stringify(a.name ? a : keyAlg), JSON.stringify(keyAlg), pub._m.der, toHex(sig), toHex(utf8(input)));
      }
      if (!ok) throw new Error("JsonWebTokenError: invalid signature");
      const payload = unb64json(parts[1]);
      const now = Math.floor(Date.now() / 1000), tol = o.clockTolerance || 0;
      if (!o.ignoreExpiration && typeof payload.exp === "number" && now >= payload.exp + tol)
        throw new Error("TokenExpiredError: jwt expired");
      if (typeof payload.nbf === "number" && now + tol < payload.nbf) throw new Error("NotBeforeError: jwt not active");
      if (o.audience !== undefined) {
        const want = [].concat(o.audience), got = [].concat(payload.aud === undefined ? [] : payload.aud);
        if (!want.some(w => got.includes(w))) throw new Error("JsonWebTokenError: jwt audience invalid. expected: " + want.join(" or "));
      }
      if (o.issuer !== undefined && ![].concat(o.issuer).includes(payload.iss))
        throw new Error("JsonWebTokenError: jwt issuer invalid. expected: " + [].concat(o.issuer).join(" or "));
      if (o.subject !== undefined && payload.sub !== o.subject) throw new Error("JsonWebTokenError: jwt subject invalid. expected: " + o.subject);
      return o.complete ? { header, payload, signature: parts[2] } : payload;
    },
  });
  globalThis.jwt = jwt;

  // ---- response ----------------------------------------------------------

  // A streamed body (Server-Sent Events, NDJSON): its lines, or each
  // event's data, as text or parsed JSON. The whole answer is here when
  // a handler runs (OxIDE reads it to the end first).
  class TextStreamResponse {
    constructor(text, kind) { this._text = text; this._kind = kind; }
    _items() {
      const lines = this._text.split(/\r?\n/);
      const items = [];
      if (this._kind === "sse") {
        let data = [];
        for (const l of lines) {
          if (l === "") { if (data.length) items.push(data.join("\n")); data = []; }
          else if (l.startsWith("data:")) data.push(l.slice(5).replace(/^ /, ""));
        }
        if (data.length) items.push(data.join("\n"));
      } else {
        for (const l of lines) if (l.trim() !== "") items.push(l);
      }
      return items.map(s => { try { return JSON.parse(s); } catch (e) { return s; } });
    }
    onEachLine(subscriber, onFinish) {
      let stopped = false;
      const unsubscribe = () => { stopped = true; };
      for (const item of this._items()) { if (stopped) break; subscriber(item, unsubscribe); }
      if (typeof onFinish === "function") onFinish();
    }
    onEachMessage(subscriber, onFinish) {
      let stopped = false;
      const unsubscribe = () => { stopped = true; };
      const output = () => { throw new Error("Sending back to the server needs a WebSocket request, which OxIDE's HTTP Client doesn't run"); };
      for (const item of this._items()) { if (stopped) break; subscriber(item, unsubscribe, output); }
      if (typeof onFinish === "function") onFinish();
    }
    toString() { return this._text; }
  }

  let response;
  if (state.response) {
    const Rs = state.response;
    const headers = Rs.headers || [];
    let body = Rs.body;
    if (Rs.bodyKind === "json") { try { body = JSON.parse(Rs.body); } catch (e) { body = Rs.body; } }
    else if (Rs.bodyKind === "xml") body = parseDocument(Rs.body, false);
    else if (Rs.bodyKind === "sse" || Rs.bodyKind === "ndjson") body = new TextStreamResponse(Rs.body, Rs.bodyKind);
    const values = n => headers.filter(h => h[0].toLowerCase() === String(n).toLowerCase()).map(h => h[1]);
    const cookies = values("set-cookie").map(line => {
      const [pair, ...attrs] = line.split(";");
      const i = pair.indexOf("=");
      const c = { name: pair.slice(0, i).trim(), value: pair.slice(i + 1).trim(), domain: null, path: null, expires: null, maxAge: null, secure: false, httpOnly: false, sameSite: null };
      for (const a of attrs) {
        const j = a.indexOf("="), k = (j < 0 ? a : a.slice(0, j)).trim().toLowerCase(), v = j < 0 ? "" : a.slice(j + 1).trim();
        if (k === "domain") c.domain = v;
        else if (k === "path") c.path = v;
        else if (k === "expires") c.expires = v;
        else if (k === "max-age") c.maxAge = parseInt(v, 10);
        else if (k === "secure") c.secure = true;
        else if (k === "httponly") c.httpOnly = true;
        else if (k === "samesite") c.sameSite = v;
      }
      return Object.freeze(c);
    });
    response = Object.freeze({
      status: Rs.status,
      body,
      headers: Object.freeze({
        valueOf(name) { const v = values(name); return v.length ? v[0] : null; },
        valuesOf(name) { return values(name); },
        all() { return headers.map(h => ({ name: h[0], value: h[1] })); },
      }),
      contentType: Object.freeze({ mimeType: (Rs.contentType || {}).mimeType || null, charset: (Rs.contentType || {}).charset || null }),
      cookies() { return cookies.slice(); },
      cookiesByName(name) { return cookies.filter(c => c.name === name); },
    });
  }

  globalThis.client = Object.freeze(client);
  globalThis.request = request;
  if (response) globalThis.response = response;

  // What the scripts left, for the host.
  return function () {
    const plain = v => (v instanceof DomNode ? serialize(v) : v === undefined ? null : v);
    const o = {};
    for (const [k, v] of globals) o[k] = plain(v);
    const vars = {};
    for (const [k, v] of variables) vars[k] = plain(v);
    return JSON.stringify({ globals: o, globalHeaders: Array.from(globalHeaders), variables: vars });
  };
})
