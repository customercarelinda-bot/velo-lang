// A fresh wasm32-browser instance has no filesystem, clock, network or host callbacks.
// This file is shared by the browser worker and the Node verification script.
export function standardInput(id, supplied) {
  if (typeof supplied !== "string" || supplied.length > 2048)
    throw new Error("输入上限为 2048 个字符。")
  const rows = supplied.trim().split(/\r\n?|\n/).map(line => line.trim().split(/\s+/))
  if (id === "add") {
    if (rows.length !== 1 || rows[0].length !== 2) throw new Error("请在同一行输入两个整数。")
  } else if (id === "sort") {
    if (rows.length !== 1 || rows[0].length > 128) throw new Error("请在同一行输入 1 至 128 个整数。")
  } else if (id === "matrix") {
    if (rows.length !== 2 || rows.some(line => line.length !== 4))
      throw new Error("请输入两行，每行依次填写一个 2 × 2 矩阵的四个整数。")
  } else throw new Error("未知示例。")
  // Keeping absolute values at most 10^9 also bounds every matrix result by 2×10^18.
  return rows.map(row => row.map(s => {
    if (!/^[+-]?[0-9]+$/.test(s) || Math.abs(Number(s)) > 1e9)
      throw new Error("请输入绝对值不超过 10 亿的十进制整数，用空格分隔。")
    return String(Number(s))
  }).join(" ")).join("\n") + "\n"
}

export async function runModule(binary, stdin) {
  if (binary.byteLength > 65536) throw new Error("示例模块超过大小上限。")
  const { instance } = await WebAssembly.instantiate(binary, {})
  const api = instance.exports
  const data = new TextEncoder().encode(stdin)
  const start = api.velo_alloc(data.length) >>> 0
  new Uint8Array(api.memory.buffer, start, data.length).set(data)
  api.velo_input(start, data.length)
  api._start()
  const ptr = api.velo_output_ptr() >>> 0
  const len = api.velo_output_len() >>> 0
  if (len > 16384 || api.memory.buffer.byteLength > 8 * 1024 * 1024)
    throw new Error("演练超出资源上限。")
  return new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array(api.memory.buffer, ptr, len))
}
