import { runModule, standardInput } from "./runtime.mjs"

self.onmessage = async ({ data: { id, url, input } }) => {
  try {
    const stdin = standardInput(id, input)
    const response = await fetch(url, { mode: "same-origin" })
    if (!response.ok) throw new Error("未能加载示例模块，请检查网络再试。")
    const binary = await response.arrayBuffer()
    self.postMessage({ running: true })
    const output = await runModule(binary, stdin)
    self.postMessage({ output })
  } catch (e) {
    const message = e instanceof WebAssembly.RuntimeError
      ? "程序运行出错，请确认输入格式。" : String(e.message || e)
    self.postMessage({ error: message })
  }
}
