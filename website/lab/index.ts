import add from "./add.vl?raw"
import sort from "./sort.vl?raw"
import matrix from "./matrix.vl?raw"
import addWasm from "./add.wasm?url&no-inline"
import sortWasm from "./sort.wasm?url&no-inline"
import matrixWasm from "./matrix.wasm?url&no-inline"
import inputs from "./inputs.json"
import addPy from "../../benchmarks/suite/web/add.py?raw"
import sortPy from "../../benchmarks/suite/web/sort.py?raw"
import matrixPy from "../../benchmarks/suite/web/matrix.py?raw"
import addCpp from "../../benchmarks/suite/web/add.cpp?raw"
import sortCpp from "../../benchmarks/suite/web/sort.cpp?raw"
import matrixCpp from "../../benchmarks/suite/web/matrix.cpp?raw"

const presets = [
  { id: "add", title: "A + B", velo: add, cpp: addCpp, python: addPy, url: addWasm,
    hint: "同一行输入两个整数，用空格分隔。" },
  { id: "sort", title: "快排与哈希统计", velo: sort, cpp: sortCpp, python: sortPy, url: sortWasm,
    hint: "同一行输入 1 至 128 个整数。第一行输出去重后的升序列表，第二行是去掉的重复项个数。" },
  { id: "matrix", title: "矩阵乘法", velo: matrix, cpp: matrixCpp, python: matrixPy, url: matrixWasm,
    hint: "两行分别代表矩阵 A 和 B，每行按行序输入 4 个整数，输出 2 × 2 的矩阵积 A × B。" },
] as const

// Keep the editor size independent from source line endings on the build host.
export const comparisons = presets.map(({ id, title, velo, cpp, python }) => ({
  id, title, velo: velo.trim(), python: python.trim(), cpp: cpp.trim()
}))

let active = false
function execute(id: string, url: string, input: string): Promise<string> {
  if (input.length > 2048) return Promise.reject(new Error("输入上限为 2048 个字符。"))
  if (active) return Promise.reject(new Error("请等上一轮运行结束。"))
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL("./worker.mjs", import.meta.url), { type: "module" })
    active = true
    let timer = window.setTimeout(() => finish("示例加载超时，请重试。"), 12000)
    function finish(error: string | null, output = "") {
      clearTimeout(timer)
      worker.terminate()
      active = false
      if (error) reject(new Error(error))
      else resolve(output)
    }
    worker.onmessage = ({ data }) => {
      if (data.running) {
        clearTimeout(timer)
        timer = window.setTimeout(() => finish("运行时间超过 2 秒。"), 2000)
      } else finish(data.error, data.output)
    }
    worker.onerror = () => finish("当前浏览器未能启动 WebAssembly，请刷新后再试。")
    worker.postMessage({ id, url, input })
  })
}

export const playground = presets.map(({ id, title, velo, url, hint }) => ({
  id, title, velo: velo.trim(), hint, input: inputs[id],
  run: (input: string) => execute(id, url, input)
}))
