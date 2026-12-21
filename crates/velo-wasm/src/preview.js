// Works from a local file. Each run gets fresh linear memory and scanner state.
(() => {
  "use strict";
  const bytes = Uint8Array.from(atob("VELO_MODULE"), c => c.charCodeAt(0));
  const module = WebAssembly.compile(bytes);
  async function instantiate(text = "") {
    const instance = await WebAssembly.instantiate(await module, {});
    const api = instance.exports;
    const data = new TextEncoder().encode(text);
    if (data.length) {
      const at = api.velo_alloc(data.length) >>> 0;
      new Uint8Array(api.memory.buffer, at, data.length).set(data);
      api.velo_input(at, data.length);
    }
    function output() {
      const at = api.velo_output_ptr() >>> 0;
      const size = api.velo_output_len() >>> 0;
      return new TextDecoder().decode(new Uint8Array(api.memory.buffer, at, size));
    }
    return {exports: api, output};
  }
  globalThis.Velo = { instantiate };
  if (typeof document === "undefined" || !document.getElementById("run")) return;
  const el = name => document.getElementById(name);
  const helpers = new Set(["velo_alloc", "velo_input", "velo_output_ptr", "velo_output_len"]);
  const argumentsByIndex = VELO_ARGUMENTS;
  const types = new Map();
  function selectEntry() {
    const args = types.get(el("entry").value);
    el("arguments").hidden = !args.length;
    el("parameters").value = "";
    el("parameters").placeholder = args.join("  ") + "（空格分隔）";
    el("stdout").textContent = "";
    el("status").textContent = "准备就绪";
  }
  function failure(error) {
    el("stdout").textContent = String(error);
    el("status").textContent = "运行出错";
  }
  async function run() {
    el("run").disabled = true;
    el("status").textContent = "正在运行…";
    try {
      const name = el("entry").value;
      const args = types.get(name);
      const text = el("parameters").value.trim();
      const fields = text ? text.split(/[\s,]+/) : [];
      if (fields.length !== args.length) throw new Error("需要 " + args.length + " 个参数");
      const inputs = args.map((kind, i) => {
        if (kind === "i64") return BigInt(fields[i]);
        const n = Number(fields[i]);
        if (Number.isNaN(n)) throw new Error("请检查第 " + (i + 1) + " 个参数");
        return n;
      });
      const app = await instantiate(el("stdin").value);
      globalThis.velo = app.exports;
      const result = app.exports[name](...inputs);
      const out = app.output();
      el("stdout").textContent = result === undefined ? out : out + (out ? "\n" : "") + result;
      el("status").textContent = "运行完成";
    } catch (error) {
      failure(error);
    } finally {
      el("run").disabled = false;
    }
  }
  el("run").addEventListener("click", run);
  el("entry").addEventListener("change", selectEntry);
  module.then(async compiled => {
    const funcs = WebAssembly.Module.exports(compiled).filter(e => e.kind === "function");
    funcs.forEach(({name}, i) => {
      if (helpers.has(name)) return;
      const args = argumentsByIndex[i];
      types.set(name, args);
      const title = name === "_start" ? "main()" : name + "(" + args.join(", ") + ")";
      el("entry").add(new Option(title, name));
    });
    if (types.has("_start")) el("entry").value = "_start";
    globalThis.velo = (await instantiate()).exports;
    selectEntry();
    el("run").disabled = false;
  }).catch(failure);
})();
