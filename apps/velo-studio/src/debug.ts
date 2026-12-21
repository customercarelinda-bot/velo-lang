import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import {
  ArrowDownToLine, ArrowUpFromLine, Bug, CornerDownRight, Pause, Play, Square, StepForward, createElement,
} from "lucide"
import "./debug.css"

interface DebugHooks {
  line: (path: string, line: number) => void
  output: (text: string, err?: boolean) => void
  end: () => void
  error: (text: string) => void
}

interface Response {
  type: "response"
  request_seq: number
  success: boolean
  message?: string
  body?: unknown
}
interface DebugEvent {
  type: "event"
  event: string
  body: {
    reason?: string
    output?: string
    category?: string
    description?: string
    exitCode?: number
  }
}
interface Frame {
  id: number
  name: string
  line: number
  source: { path: string; name: string }
}
interface Variable {
  name: string
  type: string
  value: string
  variablesReference: number
}
interface Breakpoint {
  line: number
  verified: boolean
  message?: string
}
type Phase = "idle" | "starting" | "running" | "paused" | "stopping"

function node<K extends keyof HTMLElementTagNameMap>(tag: K, cls: string, text = "") {
  const el = document.createElement(tag)
  el.className = cls
  el.textContent = text
  return el
}

function action(label: string, icon: typeof Bug, run: () => void, enabled: boolean) {
  const button = node("button", "dbg-action")
  button.type = "button"
  button.title = label
  button.setAttribute("aria-label", label)
  button.disabled = !enabled
  button.append(createElement(icon, { width: "16", height: "16" }))
  button.onclick = run
  return button
}

function section(label: string, content: HTMLElement) {
  const details = node("details", "dbg-section")
  details.open = true
  details.append(node("summary", "dbg-heading", label), content)
  return details
}

export class Debugger {
  private seq = 0
  private replies = new Map<number, (packet: Response) => void>()
  private listener: Promise<unknown>
  private writes = Promise.resolve()
  private phase: Phase = "idle"
  private path = ""
  private lines: number[] = []
  private verified: Breakpoint[] = []
  private conditions = new Map<number, string>()
  private session = 0
  private snapshot = 0
  private selected = 0
  private breakpointVersion = 0
  private readonly toolbar = node("div", "dbg-bar")
  private readonly status = node("div", "dbg-state")
  private readonly locals = node("div", "dbg-locals")
  private readonly frames = node("div", "dbg-frames")
  private readonly breakpoints = node("div", "dbg-points")

  constructor(root: HTMLElement, private hooks: DebugHooks) {
    this.listener = listen<Response | DebugEvent>("dap-message", ({ payload }) => {
      if (payload.type === "response") this.replies.get(payload.request_seq)?.(payload)
      else this.event(payload)
    })
    const content = node("div", "vs-debug")
    content.append(this.toolbar, this.status,
      section("局部变量", this.locals), section("调用栈", this.frames), section("断点", this.breakpoints))
    root.replaceChildren(content)
    this.state("idle")
    this.showBreakpoints()
  }

  private request<T = unknown>(command: string, args: object = {}): Promise<T> {
    const seq = ++this.seq
    const message = { type: "request", seq, command, arguments: args }
    return new Promise((resolve, reject) => {
      const timer = window.setTimeout(() => {
        this.replies.delete(seq)
        reject(new Error("调试器请求超时 · " + command))
      }, command === "launch" ? 90000 : 15000)
      this.replies.set(seq, response => {
        this.replies.delete(seq)
        clearTimeout(timer)
        if (response.success) resolve(response.body as T)
        else reject(new Error(response.message || command))
      })
      this.writes = this.writes.then(() => invoke<void>("rpc_send", { service: "dap", message }))
        .catch(error => this.replies.get(seq)?.({
          type: "response", success: false, request_seq: seq, message: String(error),
        }))
    })
  }

  private state(phase: Phase, reason = "") {
    this.phase = phase
    const running = phase === "running"
    const paused = phase === "paused"
    this.toolbar.replaceChildren(
      running ? action("暂停", Pause, () => {
        this.request("pause", { threadId: 1 }).catch(e => this.hooks.error(String(e)))
      }, true) : action("继续运行  F5", Play, () => this.resume(), paused),
      action("单步跳过", StepForward, () => this.advance("next"), paused),
      action("步入", ArrowDownToLine, () => this.advance("stepIn"), paused),
      action("步出", ArrowUpFromLine, () => this.advance("stepOut"), paused),
      action("停止调试", Square, () => this.stop(), running || paused || phase === "starting"),
    )
    const label = {
      idle: "按 F5 开始调试，点击行号左侧设置断点。",
      starting: "正在编译调试程序…", running: "程序运行中", stopping: "正在停止…",
      paused: ({ breakpoint: "命中断点", entry: "停在入口", step: "单步暂停", pause: "手动暂停" } as Record<string, string>)[reason] ?? "已暂停",
    }[phase]
    this.status.dataset.phase = phase
    this.status.replaceChildren(createElement(Bug, { width: "15", height: "15" }), node("span", "", label))
    if (!paused) {
      this.snapshot++
      this.selected = 0
      this.locals.replaceChildren(node("div", "dbg-note", "暂停时查看变量"))
      this.frames.replaceChildren(node("div", "dbg-note", "暂无栈帧"))
    }
  }

  private event({ event, body }: DebugEvent) {
    if (this.phase === "idle") return
    if (event === "output" && body.output) this.hooks.output(body.output, body.category === "stderr")
    if (event === "exited") this.hooks.output("\n调试程序退出，退出码 " + body.exitCode + "\n")
    if (event === "terminated") this.finish()
    if (event === "stopped" && this.phase !== "stopping") {
      this.state("paused", body.reason)
      if (body.description) this.hooks.output(body.description + "\n", true)
      const key = ++this.snapshot
      this.loadFrames(key).catch(e => {
        if (key === this.snapshot) this.hooks.error(String(e))
      })
    }
  }

  private finish() {
    if (this.phase === "idle") return
    this.session++
    this.state("idle")
    this.verified = []
    this.showBreakpoints()
    for (const [seq, reply] of this.replies) {
      reply({ type: "response", request_seq: seq, success: false, message: "调试会话已结束" })
    }
    this.hooks.end()
  }

  async start(path: string, lines: number[], stdin?: string) {
    if (this.phase !== "idle") throw new Error("请先停止当前调试会话")
    const key = ++this.session
    if (this.path && path !== this.path) this.conditions.clear()
    this.path = path
    this.update(lines)
    this.state("starting")
    const current = () => this.session === key && this.phase === "starting"
    try {
      await this.listener
      if (!current()) return
      await this.request("initialize", {
        adapterID: "velo", clientID: "velo-studio", pathFormat: "path",
        linesStartAt1: true, columnsStartAt1: true, supportsVariableType: true,
      })
      if (!current()) return
      const slash = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"))
      await this.request("launch", {
        program: path, cwd: slash >= 0 ? path.slice(0, slash + 1) : undefined,
        stopOnEntry: !this.lines.length, stdinFile: stdin || undefined,
      })
      if (!current()) return
      // The user can toggle a breakpoint while the debug build is running.
      do {
        const version = this.breakpointVersion
        await this.setBreakpoints()
        if (!current()) return
        if (version === this.breakpointVersion) break
      } while (true)
      this.state("running")
      await this.request("configurationDone")
    } catch (error) {
      if (key !== this.session || (this.phase as Phase) === "stopping") return
      await this.stop()
      throw error
    }
  }

  async stop() {
    if (this.phase === "idle" || this.phase === "stopping") return
    this.state("stopping")
    const key = this.session
    try {
      await this.request("disconnect", { terminateDebuggee: true })
    } catch (error) {
      if (key === this.session) this.hooks.error(String(error))
    } finally {
      if (key === this.session) this.finish()
    }
  }

  resume() { return this.advance("continue") }

  private async advance(cmd: "continue" | "next" | "stepIn" | "stepOut") {
    if (this.phase !== "paused") return
    const key = this.session
    this.state("running")
    try {
      await this.request(cmd, { threadId: 1 })
    } catch (e) {
      if (key !== this.session) return
      this.hooks.error(String(e))
      await this.stop()
    }
  }

  update(lines: number[], path?: string) {
    if (path && this.phase === "idle" && this.path !== path) {
      this.path = path
      this.conditions.clear()
    }
    this.lines = [...new Set(lines)].sort((a, b) => a - b)
    for (const n of this.conditions.keys()) if (!this.lines.includes(n)) this.conditions.delete(n)
    this.breakpointVersion++
    this.verified = []
    this.showBreakpoints()
    if (this.phase === "paused" || this.phase === "running") {
      const key = this.session
      this.setBreakpoints().catch(e => {
        if (key === this.session) this.hooks.error(String(e))
      })
    }
  }

  private async setBreakpoints() {
    const version = this.breakpointVersion
    const result = await this.request<{ breakpoints: Breakpoint[] }>("setBreakpoints", {
      source: { path: this.path },
      breakpoints: this.lines.map(line => ({ line, condition: this.conditions.get(line) })),
    })
    if (version !== this.breakpointVersion) return
    this.verified = result.breakpoints
    this.showBreakpoints()
  }

  private showBreakpoints() {
    this.breakpoints.replaceChildren()
    if (!this.lines.length) this.breakpoints.append(node("div", "dbg-note", "未设置断点，将停在首条语句"))
    this.lines.forEach((line, index) => {
      const item = node("div", "dbg-point")
      const info = this.verified[index]
      const jump = node("button", "dbg-jump", "第 " + line + " 行")
      jump.onclick = () => this.hooks.line(this.path, line)
      jump.title = this.path || jump.textContent!
      const input = node("input", "dbg-condition")
      input.placeholder = "添加条件"
      input.setAttribute("aria-label", jump.textContent + "断点条件")
      input.spellcheck = false
      input.value = this.conditions.get(line) ?? ""
      input.onkeydown = e => { if (e.key === "Enter") input.blur() }
      input.onchange = () => {
        this.conditions.set(line, input.value.trim())
        this.update(this.lines)
      }
      item.append(jump, input)
      if (info && !info.verified) item.append(node("span", "dbg-unbound", info.message ?? "无可执行语句"))
      if (info?.verified && info.line !== line) item.append(node("span", "dbg-bound", "已绑定到第 " + info.line + " 行"))
      this.breakpoints.append(item)
    })
  }

  private async loadFrames(key: number) {
    const body = await this.request<{ stackFrames: Frame[] }>("stackTrace", { threadId: 1 })
    if (key !== this.snapshot) return
    const frames = body.stackFrames
    this.frames.replaceChildren()
    for (const frame of frames) {
      const button = node("button", "dbg-frame")
      button.title = frame.name + " · " + frame.source.path + ":" + frame.line
      button.dataset.id = String(frame.id)
      button.append(createElement(CornerDownRight, { width: "13", height: "13" }),
        node("span", "", frame.name), node("small", "", frame.source.name + ":" + frame.line))
      button.onclick = () => this.select(frame, key)
      this.frames.append(button)
    }
    if (frames[0]) await this.select(frames[0], key)
  }

  private async select(frame: Frame, key: number) {
    this.selected = frame.id
    for (const el of this.frames.querySelectorAll("button")) {
      el.classList.toggle("chosen", el.dataset.id === String(frame.id))
    }
    this.hooks.line(frame.source.path, frame.line)
    this.locals.replaceChildren()
    const valid = () => key === this.snapshot && this.selected === frame.id
    try {
      const result = await this.request<{ scopes: { variablesReference: number }[] }>("scopes", { frameId: frame.id })
      for (const scope of result.scopes) {
        if (!valid()) return
        await this.variables(this.locals, scope.variablesReference, valid)
      }
      if (valid() && !this.locals.childElementCount) this.locals.append(node("div", "dbg-note", "暂无局部变量"))
    } catch (error) {
      if (valid()) this.hooks.error(String(error))
    }
  }

  // References only belong to this paused snapshot. Avoid rendering stale or
  // arbitrarily large arrays when a user steps or selects a different frame.
  private async variables(parent: HTMLElement, ref: number, valid: () => boolean, start = 0) {
    const page = 64
    const { variables } = await this.request<{ variables: Variable[] }>("variables", {
      variablesReference: ref, start, count: page + 1,
    })
    if (!valid()) return
    for (const v of variables.slice(0, page)) {
      const row = node("div", "dbg-variable")
      row.title = v.name + ": " + v.type + " = " + v.value
      row.append(node("b", "", v.name), node("small", "", v.type), node("span", "", v.value))
      if (!v.variablesReference) {
        parent.append(row)
        continue
      }
      const branch = node("details", "dbg-tree")
      const summary = node("summary", "")
      const nested = node("div", "dbg-children")
      summary.append(row)
      branch.append(summary, nested)
      branch.ontoggle = () => {
        if (!branch.open || nested.childElementCount) return
        this.variables(nested, v.variablesReference, valid).catch(e => {
          if (valid()) this.hooks.error(String(e))
        })
      }
      parent.append(branch)
    }
    if (variables.length > page) {
      const more = node("button", "dbg-more", "加载更多")
      more.onclick = () => {
        more.remove()
        this.variables(parent, ref, valid, start + page).catch(e => {
          if (valid()) this.hooks.error(String(e))
        })
      }
      parent.append(more)
    }
  }
}
