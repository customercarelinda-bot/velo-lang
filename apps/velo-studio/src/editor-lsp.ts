import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import type { Text } from "@codemirror/state"
import type { ViewUpdate } from "@codemirror/view"

type Position = { line: number; character: number }
type Span = { start: Position; end: Position }
type TextEdit = { range: Span; newText: string }
type Markup = string | { value: string }
type Symbol = { name: string; kind: number; location: { range: Span } }
export type Issue = { message: string; severity?: number; range: Span }
export type Suggestion = {
  label: string
  insertText?: string
  filterText?: string
  detail?: string
  kind?: number
  documentation?: Markup
  textEdit?: TextEdit
}
export type Hover = { contents: Markup; range?: Span }
type Packet = {
  id?: number
  method?: string
  result?: unknown
  error?: { message: string }
  params?: { uri: string; version?: number; diagnostics: Issue[] }
}

interface Hooks {
  diagnostics: (errors: Issue[]) => void
  outline: (symbols: Symbol[]) => void
  status: (online: boolean, reason?: string) => void
}

export function documentUri(path: string) {
  if (!path) return "untitled:script.vl"
  // Tauri may return a verbatim path from std::fs::canonicalize on Windows.
  let normal = path.replace(/^\\\\\?\\UNC\\/i, "\\\\").replace(/^\\\\\?\\/, "").replaceAll("\\", "/")
  const uri = new URL("file:///")
  if (normal.startsWith("//")) {
    const slash = normal.indexOf("/", 2)
    uri.hostname = normal.slice(2, slash)
    normal = normal.slice(slash)
  }
  uri.pathname = normal.replaceAll("%", "%25")
  return uri.href
}

// LSP positions and CodeMirror offsets both count UTF-16 code units. Only
// the editor's line number starts at 1. Clamp stale ranges at line ends.
export function position(doc: Text, offset: number): Position {
  const line = doc.lineAt(offset)
  return { line: line.number - 1, character: offset - line.from }
}

export function offset(doc: Text, pos: Position): number {
  if (pos.line >= doc.lines) return doc.length
  const line = doc.line(Math.max(1, pos.line + 1))
  return Math.min(line.to, line.from + Math.max(0, pos.character))
}

export function plain(value: Markup) {
  return typeof value === "string" ? value : value.value
}

export class EditorLsp {
  private pending = new Map<number, (packet: Packet) => void>()
  private outgoing = Promise.resolve()
  private nextId = 0
  private connected = false
  private uri = ""
  private revision = 0
  private timer?: number
  private doc?: Text

  constructor(private hooks: Hooks) {
    this.connect().catch(error => {
      hooks.status(false, String(error))
    })
  }

  private async connect() {
    await listen<Packet>("lsp-message", ({ payload }) => {
      if (payload.id != null) {
        this.pending.get(payload.id)?.(payload)
      } else if (payload.method === "textDocument/publishDiagnostics") {
        const p = payload.params
        if (p?.uri === this.uri && (p.version == null || p.version === this.revision)) {
          this.hooks.diagnostics(p.diagnostics)
        }
      }
    })
    await this.request("initialize", {
      processId: null, rootUri: null, locale: "zh-CN",
      clientInfo: { name: "Velo Studio", version: __STUDIO_VERSION__ },
      capabilities: {
        general: { positionEncodings: ["utf-16"] },
        textDocument: {
          completion: { completionItem: { snippetSupport: false } },
          publishDiagnostics: { versionSupport: true },
          documentSymbol: { hierarchicalDocumentSymbolSupport: false },
          hover: { contentFormat: ["markdown", "plaintext"] },
          synchronization: { didSave: true },
        },
      },
      initializationOptions: { debounceMs: 120 },
    })
    this.send("initialized", {})
    this.connected = true
    this.hooks.status(true)
    if (this.doc && this.uri) this.didOpen()
  }

  // Serialize writes, not replies. A slow hover must not hold up didChange,
  // and a completion request must never overtake the edits it refers to.
  private send(method: string, params: unknown, id?: number) {
    const message = { jsonrpc: "2.0", id, method, params }
    this.outgoing = this.outgoing.then(() => invoke<void>("rpc_send", { service: "lsp", message }))
      .catch(error => {
        if (id != null) this.pending.get(id)?.({ error: { message: String(error) } })
        this.hooks.status(false)
      })
  }

  private request<T>(method: string, params: unknown): Promise<T> {
    const id = ++this.nextId
    return new Promise((resolve, reject) => {
      const timer = window.setTimeout(() => {
        this.pending.delete(id)
        reject(new Error("语言服务请求超时 · " + method))
      }, 12000)
      this.pending.set(id, response => {
        clearTimeout(timer)
        this.pending.delete(id)
        if (response.error) reject(new Error(response.error.message))
        else resolve(response.result as T)
      })
      this.send(method, params, id)
    })
  }

  open(path: string, doc: Text) {
    if (this.uri && this.connected) {
      this.send("textDocument/didClose", { textDocument: { uri: this.uri } })
    }
    clearTimeout(this.timer)
    // Project manifests are editable, but aren't Velo source buffers.
    this.uri = /\.toml$/i.test(path) ? "" : documentUri(path)
    this.doc = doc
    this.revision++
    if (this.connected && this.uri) this.didOpen()
  }

  private didOpen() {
    this.send("textDocument/didOpen", {
      textDocument: { uri: this.uri, languageId: "velo", version: this.revision, text: this.doc!.toString() },
    })
    this.fetchSymbols()
  }

  change(update: ViewUpdate) {
    this.doc = update.state.doc
    this.revision++
    if (!this.connected || !this.uri) return
    const doc = update.startState.doc
    const changes: { range: Span; text: string }[] = []
    update.changes.iterChanges((from, to, _fromB, _toB, inserted) => {
      changes.push({ range: { start: position(doc, from), end: position(doc, to) }, text: inserted.toString() })
    })
    // All offsets refer to the initial document, but LSP applies edits in sequence.
    this.send("textDocument/didChange", {
      textDocument: { uri: this.uri, version: this.revision }, contentChanges: changes.reverse(),
    })
    this.fetchSymbols()
  }

  saved() {
    if (this.connected && this.uri) this.send("textDocument/didSave", { textDocument: { uri: this.uri } })
  }

  private fetchSymbols() {
    clearTimeout(this.timer)
    const revision = this.revision
    this.timer = window.setTimeout(async () => {
      try {
        const items = await this.request<Symbol[]>("textDocument/documentSymbol", { textDocument: { uri: this.uri } })
        if (revision === this.revision) this.hooks.outline(items ?? [])
      } catch {
        if (revision === this.revision) this.hooks.outline([])
      }
    }, 185)
  }

  async query<T>(method: "completion" | "hover", doc: Text, at: number) {
    if (!this.connected || !this.uri || doc !== this.doc) return null
    const revision = this.revision
    const result = await this.request<T>("textDocument/" + method, {
      textDocument: { uri: this.uri }, position: position(doc, at),
    }).catch(() => null)
    return revision === this.revision ? result : null
  }

  async format() {
    if (!this.connected || !this.uri) throw new Error("语言服务尚未就绪")
    const revision = this.revision
    const edits = await this.request<TextEdit[]>("textDocument/formatting", {
      textDocument: { uri: this.uri }, options: { tabSize: 4, insertSpaces: true },
    })
    if (revision !== this.revision) throw new Error("文档已改变，请重新格式化")
    return edits ?? []
  }
}
