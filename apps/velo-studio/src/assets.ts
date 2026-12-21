import { invoke } from "@tauri-apps/api/core"
import { createElement, type IconNode, AudioLines, Copy, Image, RefreshCw, Type, Table2, Maximize2, X } from "lucide"
import "./assets.css"

type Asset = { path: string; size: number; mime: string }
type Catalog = { directory: string; files: Asset[] }
type Grid = { sheet: string; rows: string[][]; truncated: boolean }
function tablePreview(grid: Grid) {
  const table = element("table")
  const width = Math.max(0, ...grid.rows.map(row => row.length))
  for (const [index, values] of grid.rows.entries()) {
    const row = table.insertRow()
    for (let i = 0; i < width; i++) {
      const cell = element(index ? "td" : "th", values[i] ?? "")
      cell.title = cell.textContent ?? ""
      row.append(cell)
    }
  }
  return table
}
const icon = (shape: IconNode) => createElement(shape, { width: "16", height: "16", "aria-hidden": "true" })
function element<K extends keyof HTMLElementTagNameMap>(tag: K, text = "", cls = "") {
  const node = document.createElement(tag)
  node.textContent = text
  node.className = cls
  return node
}
function size(bytes: number) {
  if (bytes < 1024) return bytes + " B"
  return bytes < 1048576 ? (bytes / 1024).toFixed(1) + " KB" : (bytes / 1048576).toFixed(1) + " MB"
}

export class AssetPanel {
  private folder = ""
  private catalogRevision = 0
  private selection = 0
  private current = ""
  private files: Asset[] = []
  private list = element("div", "", "assetList")
  private preview = element("div", "", "assetPreview")
  private search = element("input")
  private heading = element("div", "资产预览", "sidehead")
  private counter = element("span", "", "badge")
  private objectUrl = ""
  private font?: FontFace
  private expanded = element("dialog", "", "assetModal")

  constructor(root: HTMLElement, toast: (message: string, failed?: boolean) => void) {
    const reload = element("button")
    reload.title = "重新扫描 assets 文件夹"
    reload.append(icon(RefreshCw))
    reload.onclick = () => this.open(this.folder)
    this.heading.append(this.counter, element("span", "", "stretch"), reload)
    this.search.type = "search"
    this.search.placeholder = "搜索 assets/ 中的文件"
    this.search.setAttribute("aria-label", "按相对路径搜索资产")
    this.search.oninput = () => this.drawList()
    this.list.setAttribute("aria-label", "工程资产")
    root.append(this.heading, this.search, this.list, this.preview)
    this.expanded.setAttribute("aria-label", "放大预览")
    document.body.append(this.expanded)
    this.toast = toast
  }
  private toast: (message: string, failed?: boolean) => void

  close() {
    this.catalogRevision++
    this.clearPreview()
  }

  async open(folder: string, target?: string) {
    const id = ++this.catalogRevision
    if (folder !== this.folder) {
      this.folder = folder
      this.search.value = this.current = ""
    }
    if (target) {
      this.current = target
      this.search.value = ""
    }
    this.clearPreview()
    this.heading.title = ""
    this.counter.textContent = "…"
    this.files = []
    this.list.replaceChildren(element("span", "正在扫描资产…", "quiet"))
    try {
      const { directory, files } = await invoke<Catalog>("asset_catalog", { folder })
      if (id !== this.catalogRevision) return
      this.heading.title = directory
      this.counter.textContent = String(files.length)
      this.files = files
      this.drawList()
      if (target) this.list.querySelector(".selected")?.scrollIntoView({ block: "nearest" })
    } catch (error) {
      if (id !== this.catalogRevision) return
      this.counter.textContent = "0"
      this.list.replaceChildren(element("span", String(error), "quiet bad"))
    }
  }

  private drawList() {
    const query = this.search.value.trim().toLowerCase()
    const found = this.files.filter(file => file.path.toLowerCase().includes(query))
    this.list.replaceChildren()
    if (!found.length) {
      this.clearPreview()
      this.list.append(element("div", this.files.length ? "没有匹配的文件" :
        "将图片、音频、表格或字体放入下方目录，再点击右上角刷新。", "quiet"))
      if (!this.files.length) this.list.append(element("code", this.heading.title, "quiet"))
      return
    }
    const selected = found.find(f => f.path === this.current) ?? found[0]
    for (const file of found) {
      const kind = /\.(csv|xlsx)$/i.test(file.path) ? "table" : file.mime.split("/")[0]
      const row = element("button", "", "assetRow " + kind)
      row.title = "assets/" + file.path
      row.append(icon(kind === "audio" ? AudioLines : kind === "font" ? Type : kind === "table" ? Table2 : Image), element("span", file.path))
      row.onclick = () => this.select(file, row)
      this.list.append(row)
      if (file === selected) {
        if (this.current !== file.path || !this.preview.hasChildNodes()) this.select(file, row)
        else row.classList.add("selected")
      }
    }
  }

  private clearPreview() {
    this.selection++
    if (this.expanded.open) this.expanded.close()
    this.expanded.replaceChildren()
    const audio = this.preview.querySelector("audio")
    audio?.pause()
    this.preview.replaceChildren()
    if (this.objectUrl) URL.revokeObjectURL(this.objectUrl)
    this.objectUrl = ""
    if (this.font) document.fonts.delete(this.font)
    this.font = undefined
  }

  private enlarge(stage: HTMLElement, path: string, title: HTMLElement) {
    const button = element("button")
    button.title = "放大预览"
    button.append(icon(Maximize2))
    button.onclick = () => {
      const header = element("div", "", "assetTitle")
      const close = element("button")
      close.title = "关闭预览"
      close.append(icon(X))
      close.onclick = () => this.expanded.close()
      header.append(element("span", path), close)
      this.expanded.replaceChildren(header, stage)
      const id = this.selection
      this.expanded.onclose = () => {
        if (id === this.selection) this.preview.append(stage)
      }
      this.expanded.showModal()
    }
    title.append(button)
  }

  private async select(file: Asset, row: HTMLButtonElement) {
    this.clearPreview()
    const id = this.selection
    this.current = file.path
    this.list.querySelector(".selected")?.classList.remove("selected")
    row.classList.add("selected")
    const title = element("div", "", "assetTitle")
    const copy = element("button")
    copy.append(icon(Copy))
    copy.title = "复制相对路径"
    const path = "assets/" + file.path
    copy.onclick = () => navigator.clipboard.writeText(path)
      .then(() => this.toast("已复制 " + path), () => this.toast("复制失败，请选中资产路径复制", true))
    title.append(element("span", path), copy)
    const meta = element("span", size(file.size), "assetMeta")
    const stage = element("div", "载入中…", "assetStage")
    this.preview.append(title, meta, stage)
    const failed = () => { stage.textContent = "无法解码，请检查文件格式。" }
    try {
      if (/\.(csv|xlsx)$/i.test(file.path)) {
        const grid = await invoke<Grid>("preview_table", { folder: this.folder, relative: file.path })
        if (id !== this.selection) return
        if (grid.sheet) meta.textContent += " · " + grid.sheet
        if (grid.truncated) meta.textContent += " · 已截取前 100 行、24 列，每格最多 256 个字符"
        if (!grid.rows.length) {
          stage.textContent = grid.truncated ? "预览范围内没有数据" : "空表格"
          return
        }
        stage.classList.add("tableStage")
        stage.replaceChildren(tablePreview(grid))
        this.enlarge(stage, path, title)
        return
      }
      const data = await invoke<ArrayBuffer>("preview_asset", { folder: this.folder, relative: file.path })
      if (id !== this.selection) return
      if (file.mime.startsWith("font/")) {
        const face = await new FontFace("VeloPreview" + id, data).load()
        if (id !== this.selection) return
        document.fonts.add(face)
        this.font = face
        const text = element("div", "VeloPlay\n晴空与星辰\n0123456789", "fontSample")
        text.style.fontFamily = face.family
        text.contentEditable = "plaintext-only"
        text.title = "点击修改预览文字"
        stage.replaceChildren(text)
        return
      }
      this.objectUrl = URL.createObjectURL(new Blob([data], { type: file.mime }))
      if (file.mime.startsWith("audio/")) {
        const audio = element("audio")
        audio.controls = true
        audio.preload = "metadata"
        audio.onloadedmetadata = () => { meta.textContent += "   ·   " + audio.duration.toFixed(2) + " s" }
        audio.onerror = failed
        audio.src = this.objectUrl
        stage.replaceChildren(audio)
      } else {
        // Keep SVG in an image context with scripting and external loads
        // disabled. No asset content becomes HTML or a navigation target.
        const image = element("img")
        image.draggable = false
        image.alt = file.path
        image.onload = () => { meta.textContent += "   ·   " + image.naturalWidth + " × " + image.naturalHeight }
        image.onerror = failed
        image.src = this.objectUrl
        stage.classList.add("checkerboard")
        stage.replaceChildren(image)
        this.enlarge(stage, path, title)
      }
    } catch (error) {
      if (id !== this.selection) return
      stage.textContent = String(error)
      stage.classList.add("bad")
    }
  }
}
