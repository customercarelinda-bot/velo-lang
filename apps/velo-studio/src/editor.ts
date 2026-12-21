import { EditorState, Compartment, StateEffect, StateField } from "@codemirror/state"
import type { Extension, Text } from "@codemirror/state"
import {
  EditorView, Decoration, GutterMarker, drawSelection, dropCursor, gutter,
  highlightActiveLine, highlightActiveLineGutter, highlightSpecialChars,
  hoverTooltip, keymap, lineNumbers, rectangularSelection,
} from "@codemirror/view"
import {
  defaultKeymap, history, historyKeymap, indentWithTab,
} from "@codemirror/commands"
import { bracketMatching, foldGutter, foldKeymap, indentOnInput } from "@codemirror/language"
import {
  acceptCompletion, autocompletion, closeBrackets, closeBracketsKeymap, closeCompletion,
  completionKeymap, insertCompletionText,
} from "@codemirror/autocomplete"
import type { Completion, CompletionSource } from "@codemirror/autocomplete"
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search"
import { lintKeymap, setDiagnostics } from "@codemirror/lint"
import type { Diagnostic } from "@codemirror/lint"
import { veloHighlight, veloLanguage } from "./editor-language"
import { EditorLsp, offset, plain, position } from "./editor-lsp"
import type { Hover, Issue, Suggestion } from "./editor-lsp"
import "./editor.css"

export interface EditorHooks {
  change: (text: string) => void
  cursor: (line: number, column: number) => void
  diagnostics: (list: { line: number; column: number; message: string; severity: number }[]) => void
  outline: (list: { line: number; name: string; kind: number }[]) => void
  breakpoint: (line: number) => void
  status: (ready: boolean, reason?: string) => void
}

interface Marks {
  lines: Set<number>
  current?: number
}

const showMarks = StateEffect.define<Marks>()
const marks = StateField.define<Marks>({
  create: () => ({ lines: new Set() }),
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(showMarks)) return effect.value
    return value
  },
  provide: field => EditorView.decorations.compute([field, "doc"], state => {
    const { current } = state.field(field)
    if (!current || current < 1 || current > state.doc.lines) return Decoration.none
    return Decoration.set([Decoration.line({ class: "vl-executing" }).range(state.doc.line(current).from)])
  }),
})

class Mark extends GutterMarker {
  constructor(readonly label: string, readonly style: string) { super() }
  toDOM() {
    const node = document.createElement("span")
    node.className = this.style
    node.title = this.label
    return node
  }
}
const stop = new Mark("取消断点", "vl-stop")
const current = new Mark("当前执行行", "vl-current")

function debugGutter(toggle: EditorHooks["breakpoint"]) {
  return gutter({
    class: "vl-breakpoints",
    renderEmptyElements: true,
    lineMarker(view, line) {
      const number = view.state.doc.lineAt(line.from).number
      const selected = view.state.field(marks)
      return number === selected.current ? current : selected.lines.has(number) ? stop : null
    },
    lineMarkerChange: v => v.startState.field(marks) !== v.state.field(marks),
    domEventHandlers: {
      mousedown(view, line, event) {
        if ((event as MouseEvent).button !== 0) return false
        toggle(view.state.doc.lineAt(line.from).number)
        return true
      },
    },
  })
}

const completionTypes: Record<number, string> = {
  2: "method", 3: "function", 5: "property", 6: "variable", 7: "class",
  8: "interface", 9: "namespace", 10: "property", 13: "enum", 14: "keyword",
  17: "file", 19: "namespace", 20: "enum", 21: "constant", 22: "type", 25: "type",
}

export function completions(lsp: EditorLsp): CompletionSource {
  return async ctx => {
    const doc = ctx.state.doc
    const before = doc.sliceString(doc.lineAt(ctx.pos).from, ctx.pos)
    const include = /^\s*include\s*["<][^">]*$/.test(before)
    const word = ctx.matchBefore(/[A-Za-z_]\w*$/)
    const decorator = /@\w*$/.test(before)
    if (!ctx.explicit && !include && !word && !decorator && !before.endsWith(".")) return null
    const items = await lsp.query<Suggestion[]>("completion", doc, ctx.pos)
    if (!items?.length || ctx.aborted) return null
    const options: Completion[] = items.map(item => {
      const option: Completion = {
        label: decorator ? item.filterText ?? item.label.replace(/^@/, "") : item.label,
        displayLabel: item.label, type: completionTypes[item.kind ?? 0],
        detail: item.detail, info: item.documentation && plain(item.documentation),
      }
      const edit = item.textEdit
      if (edit) {
        option.apply = view => {
          if (view.state.doc !== doc) return
          view.dispatch(insertCompletionText(view.state, edit.newText,
            offset(doc, edit.range.start), offset(doc, edit.range.end)))
        }
      } else if (item.insertText) {
        option.apply = decorator ? item.insertText.replace(/^@/, "") : item.insertText
      }
      return option
    })
    if (include) return { from: ctx.pos, options, filter: false }
    return { from: word?.from ?? ctx.pos, options, validFor: /^\w*$/ }
  }
}

function typeTooltip(lsp: EditorLsp) {
  return hoverTooltip(async (view, at, side) => {
    const { state } = view
    const word = state.wordAt(at)
    if (!word || (side < 0 && word.from === at) || (side > 0 && word.to === at)) return null
    const result = await lsp.query<Hover>("hover", state.doc, Math.min(at, word.to - 1))
    if (!result?.contents) return null
    const { doc } = state
    const text = plain(result.contents)
    const signature = /^~~~velo\r?\n([\s\S]*?)\r?\n~~~/.exec(text)
    return {
      pos: result.range ? offset(doc, result.range.start) : word.from,
      end: result.range ? offset(doc, result.range.end) : word.to,
      above: true,
      create() {
        // Project comments are untrusted. Never inject Markdown or HTML in a WebView.
        const dom = document.createElement("div")
        dom.className = "vl-hover"
        if (signature) {
          const code = document.createElement("code")
          code.textContent = signature[1]
          dom.appendChild(code)
        }
        dom.append(text.slice(signature?.[0].length ?? 0).trim())
        return { dom }
      },
    }
  }, { hoverTime: 320 })
}

const severity: Diagnostic["severity"][] = ["error", "error", "warning", "info", "hint"]

function diagnostic(doc: Text, issue: Issue): Diagnostic {
  const from = offset(doc, issue.range.start)
  return {
    from, to: Math.max(from, offset(doc, issue.range.end)), severity: severity[issue.severity ?? 1] ?? "error",
    message: issue.message, source: "Velo",
  }
}

function palette(dark: boolean) {
  return [EditorView.theme({}, { dark }), EditorView.editorAttributes.of({ class: dark ? "vl-dark" : "vl-light" })]
}

export class VeloEditor {
  private view: EditorView
  private lsp: EditorLsp
  private themeSlot = new Compartment()
  private dark = true
  private common: Extension
  private path = ""
  private recent = new Map<string, { state: EditorState; scroll: ReturnType<EditorView["scrollSnapshot"]> }>()

  constructor(parent: HTMLElement, private hooks: EditorHooks) {
    this.lsp = new EditorLsp({
      status: hooks.status,
      diagnostics: issues => {
        const { state } = this.view
        this.view.dispatch(setDiagnostics(state, issues.map(issue => diagnostic(state.doc, issue))))
        hooks.diagnostics(issues.map(issue => ({
          line: issue.range.start.line + 1, column: issue.range.start.character + 1,
          severity: issue.severity ?? 1, message: issue.message,
        })))
      },
      outline: list => hooks.outline(list.map(item => ({
        name: item.name, kind: item.kind, line: item.location.range.start.line + 1,
      }))),
    })
    this.common = [
      marks, debugGutter(hooks.breakpoint), lineNumbers(), foldGutter(), highlightActiveLineGutter(),
      history(), drawSelection(), dropCursor(), rectangularSelection(), highlightSpecialChars(),
      highlightActiveLine(), highlightSelectionMatches(), bracketMatching(), closeBrackets(),
      EditorState.allowMultipleSelections.of(true), EditorState.tabSize.of(4), indentOnInput(),
      EditorView.contentAttributes.of({ "aria-label": "Velo 源码编辑器", spellcheck: "false" }),
      EditorState.phrases.of({
        "Find": "查找", "Replace": "替换", "next": "下一个", "previous": "上一个", "all": "全部",
        "match case": "区分大小写", "regexp": "正则", "by word": "全词", "replace": "替换",
        "replace all": "全部替换", "close": "关闭", "Fold line": "折叠", "Unfold line": "展开",
      }),
      veloLanguage, veloHighlight, typeTooltip(this.lsp),
      autocompletion({
        override: [completions(this.lsp)], maxRenderedOptions: 24,
        activateOnCompletion: item => item.label.endsWith("/"),
      }),
      keymap.of([
        ...closeBracketsKeymap, ...completionKeymap, { key: "Tab", run: acceptCompletion },
        ...defaultKeymap, ...searchKeymap, ...historyKeymap, ...foldKeymap, ...lintKeymap, indentWithTab,
      ]),
      EditorView.updateListener.of(update => {
        if (update.docChanged) {
          this.lsp.change(update)
          hooks.change(this.text())
        }
        if (update.selectionSet || update.docChanged) {
          const p = position(update.state.doc, update.state.selection.main.head)
          hooks.cursor(p.line + 1, p.character + 1)
        }
      }),
    ]
    this.view = new EditorView({ parent, state: this.state("") })
    // WebView2 updates devicePixelRatio when the window crosses displays,
    // even when its CSS size is unchanged. Remeasure gutters and cursors.
    const trackScale = () => {
      const scale = matchMedia("(resolution: " + window.devicePixelRatio + "dppx)")
      scale.addEventListener("change", () => {
        this.view.requestMeasure()
        trackScale()
      }, { once: true })
    }
    trackScale()
  }

  private state(doc: string) {
    return EditorState.create({ doc, extensions: [this.common, this.themeSlot.of(palette(this.dark))] })
  }

  open(path: string, text: string) {
    // Keep each named file's undo stack and scroll position independent. Never
    // restore a state if its on-disk or in-memory text was replaced elsewhere.
    if (this.path && this.view.state.doc.length <= 2_000_000) {
      closeCompletion(this.view)
      this.recent.set(this.path, { state: this.view.state, scroll: this.view.scrollSnapshot() })
    }
    const cached = this.recent.get(path)
    this.recent.delete(path)
    if (this.recent.size > 12) this.recent.delete(this.recent.keys().next().value!)
    this.path = path
    if (cached && cached.state.doc.toString() === text.replace(/\r\n?/g, "\n")) {
      this.view.setState(cached.state)
      this.view.dispatch(setDiagnostics(cached.state, []), {
        effects: [cached.scroll, showMarks.of({ lines: new Set() }), this.themeSlot.reconfigure(palette(this.dark))],
      })
    } else {
      this.view.setState(this.state(text))
    }
    this.hooks.diagnostics([])
    this.hooks.outline([])
    const p = position(this.view.state.doc, this.view.state.selection.main.head)
    this.hooks.cursor(p.line + 1, p.character + 1)
    this.lsp.open(path, this.view.state.doc)
  }

  saved() { this.lsp.saved() }
  text() { return this.view.state.doc.toString() }
  focus() { this.view.focus() }

  go(line: number, column = 1) {
    const anchor = offset(this.view.state.doc, { line: line - 1, character: column - 1 })
    this.view.dispatch({ selection: { anchor }, scrollIntoView: true })
    this.focus()
  }

  theme(dark: boolean) {
    if (this.dark === dark) return
    this.dark = dark
    this.view.dispatch({ effects: this.themeSlot.reconfigure(palette(dark)) })
  }

  markers(lines: number[], current?: number) {
    this.view.dispatch({ effects: showMarks.of({ lines: new Set(lines), current }) })
  }

  async format() {
    const edits = await this.lsp.format()
    if (!edits.length) return
    const { state } = this.view
    const pos = position(state.doc, state.selection.main.head)
    const changes = state.changes(edits.map(edit => ({
      from: offset(state.doc, edit.range.start), to: offset(state.doc, edit.range.end), insert: edit.newText,
    })))
    const anchor = offset(changes.apply(state.doc), pos)
    this.view.dispatch({ changes, selection: { anchor }, scrollIntoView: true, userEvent: "input.format" })
  }
}
