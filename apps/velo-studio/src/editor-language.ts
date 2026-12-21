import { HighlightStyle, StreamLanguage, foldService, indentUnit, syntaxHighlighting } from "@codemirror/language"
import type { StreamParser, StringStream } from "@codemirror/language"
import { tags } from "@lezer/highlight"

// CodeMirror saves a copy of this state between lines. Keep separate frames for
// literal and expression contexts so braces inside an interpolated string can nest.
type Frame =
  | { type: "literal"; end: string; raw: boolean; formatted: boolean }
  | { type: "expression"; depth: number }

interface Lexer {
  frames: Frame[]
  indent: number
  nextIndent: number
  scopes: { word: string; indent: number }[]
  last: string
  owner: string
  first: string
}

declare const __VELO_GAME_TYPES__: string[]
declare const __VELO_GAME_CONSTANTS__: string[]
declare const __VELO_GAME_SFX__: string[]
const gameTypes = new Set(__VELO_GAME_TYPES__)
const gameConstants = new Set(__VELO_GAME_CONSTANTS__)
const gameSounds = new Set(__VELO_GAME_SFX__)
const gameNamespaces = /^(?:game|input|time|audio|sfx|physics|tilemap|ui|fx|d3|net)$/

const keywords = new Set((
  "let var const static if elif else match for in while loop break continue return defer " +
  "fn await spawn yield lambda struct class enum trait impl type import from pub mod try raise " +
  "unsafe ref move and or not is case async where as catch mut include macro comptime region extern"
).split(" "))
const builtinTypes = /^(?:[iu](?:8|16|32|64|size)|f32|f64|i32x8|i64x4|f32x8|f64x4|u8x16|str|bool|char|vec[234])$/
const number = /^(?:0[xX][a-fA-F0-9_]+|0[oO][0-7_]+|0[bB][01_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?[\d_]+)?)/

function literal(s: StringStream, state: Lexer, frame: Extract<Frame, { type: "literal" }>) {
  if (s.match(frame.end)) {
    state.frames.pop()
    return "string"
  }
  if (!frame.raw && s.match(/^\\(?:u\{[\da-fA-F]{1,6}\}|.)/)) return "escape"
  if (frame.formatted) {
    if (s.match(/^(?:\{\{|\}\})/)) return "escape"
    if (s.eat("{")) {
      state.frames.push({ type: "expression", depth: 0 })
      return "interpolation"
    }
  }
  // Consume a run, not one token per character. Always advance on malformed input.
  s.next()
  while (!s.eol() && s.peek() !== frame.end[0] && (frame.raw || s.peek() !== "\\")
      && (!frame.formatted || !/[{}]/.test(s.peek()!))) s.next()
  return "string"
}

function lex(s: StringStream, state: Lexer): string | null {
  const frame = state.frames[state.frames.length - 1]
  if (frame?.type === "literal") return literal(s, state, frame)
  if (s.eatSpace()) return null
  if (s.peek() === "#") {
    const doc = s.match("###")
    s.skipToEnd()
    return doc ? "docComment" : "lineComment"
  }
  if (frame?.type === "expression") {
    if (s.peek() === "{") frame.depth++
    if (s.peek() === "}" && frame.depth-- === 0) {
      s.next()
      state.frames.pop()
      return "interpolation"
    }
  }
  const quote = s.match(/^([fr]?)("""|"|')/)
  if (quote && typeof quote !== "boolean") {
    state.frames.push({ type: "literal", end: quote[2], raw: quote[1] === "r", formatted: quote[1] === "f" })
    return "string"
  }
  if (state.last === "include" && s.match(/^<[^>\n]*>?/)) return "string"
  if (s.match(/^@game\b/)) return "gameAnnotation"
  if (s.match(/^@[a-zA-Z_]\w*/)) return "annotation"
  if (s.match(number)) return "number"
  if (s.match(/^[A-Za-z_]\w*/)) {
    const name = s.current()
    if (state.last === "fn" || state.last === "macro") return "functionName"
    if (/^(?:true|false|none|Some|Ok|Err)$/.test(name)) return "atom"
    if (/^(?:self|super|_)$/.test(name)) return "self"
    if (state.last !== "." && keywords.has(name)) return "keyword"
    if (state.last === "." && gameConstants.has(state.owner + "." + name)) return "constantName"
    if (state.last === "." && state.owner === "sfx" && gameSounds.has(name)) return "functionName"
    if (gameTypes.has(name) || (gameNamespaces.test(name) && s.match(/^\s*\./, false))) return "typeName"
    if (s.match(/^\s*(?:\[[\w., \t[\]]+\]\s*)?\(/, false)) return "functionName"
    if (state.last === ".") return "propertyName"
    if (/^[A-Z][A-Z0-9_]+$/.test(name)) return "constantName"
    if (/^[A-Z]/.test(name) || builtinTypes.test(name)) return "typeName"
    return "variableName"
  }
  if (s.match(/^(?:\.\.=?|->|=>|\|>|==|!=|<=|>=|[+\-*/%=<>?&|~^])/)) return "operator"
  return s.eat(/[()[\]{}]/) ? "bracket" : (s.next(), "punctuation")
}

const parser: StreamParser<Lexer> = {
  name: "velo",
  startState: () => ({ frames: [], scopes: [], indent: 0, nextIndent: 0, first: "", last: "", owner: "" }),
  copyState: s => ({ ...s, frames: s.frames.map(frame => ({ ...frame })), scopes: s.scopes.slice() }),
  tokenTable: {
    functionName: tags.function(tags.variableName), constantName: tags.constant(tags.variableName),
    annotation: tags.annotation, self: tags.self, interpolation: tags.special(tags.brace),
    gameAnnotation: tags.special(tags.annotation),
  },
  token(s, state) {
    if (s.sol()) {
      state.indent = s.indentation()
      state.first = state.last = state.owner = ""
    }
    const type = lex(s, state)
    if (type && type !== "lineComment" && type !== "docComment") {
      if (!state.first) {
        state.first = s.current()
        while (state.scopes.length && state.scopes[state.scopes.length - 1].indent >= state.indent) {
          state.scopes.pop()
        }
      }
      state.owner = s.current() === "." ? state.last : ""
      state.last = s.current()
    }
    if (s.eol()) {
      const open = state.frames[state.frames.length - 1]
      if (open?.type === "literal" && open.end.length === 1) state.frames.pop()
      if (state.last === ":") state.scopes.push({ word: state.first, indent: state.indent })
      if (state.last) state.nextIndent = state.indent + (/^[:([{]$/.test(state.last) ? s.indentUnit : 0)
    }
    return type
  },
  indent(state, after, context) {
    if (state.frames.length) return null
    if (/^[}\])]/.test(after)) return Math.max(0, state.nextIndent - context.unit)
    const branch = /^(?:elif|else|catch)\b/.exec(after)
    if (branch) {
      const match = branch[0] === "catch" ? /^(?:try|catch)$/ : /^(?:if|elif|while|for)$/
      for (let i = state.scopes.length - 1; i >= 0; i--) {
        if (match.test(state.scopes[i].word)) return state.scopes[i].indent
      }
    }
    return state.nextIndent
  },
  languageData: {
    commentTokens: { line: "#" },
    closeBrackets: { brackets: ["(", "[", "{", "'", '"', '"""'], stringPrefixes: ["f", "r"] },
    indentOnInput: /^\s*(?:elif|else|catch)\b.*:$|^\s*[}\])]/,
  },
}

export const veloLanguage = [
  StreamLanguage.define(parser),
  indentUnit.of("    "),
  foldService.of(({ doc }, start, end) => {
    const header = doc.lineAt(start)
    if (!/:\s*(?:#.*)?$/.test(header.text)) return null
    const indent = header.text.search(/\S/)
    let to = end
    for (let n = header.number + 1; n <= doc.lines; n++) {
      const line = doc.line(n)
      const spaces = line.text.search(/\S/)
      if (spaces < 0) continue
      if (spaces <= indent) break
      to = line.to
    }
    return to === end ? null : { from: end, to }
  }),
]

export const veloHighlight = syntaxHighlighting(HighlightStyle.define([
  { tag: tags.keyword, color: "var(--vl-keyword)", fontWeight: "600" },
  { tag: tags.self, color: "var(--vl-keyword)" },
  { tag: [tags.typeName, tags.annotation], color: "var(--vl-type)" },
  { tag: tags.special(tags.annotation), color: "var(--accent)", fontWeight: "600" },
  { tag: tags.function(tags.variableName), color: "var(--vl-function)" },
  { tag: tags.propertyName, color: "var(--vl-property)" },
  { tag: [tags.atom, tags.number, tags.constant(tags.variableName)], color: "var(--vl-number)" },
  { tag: tags.string, color: "var(--vl-string)" },
  { tag: [tags.escape, tags.special(tags.brace)], color: "var(--vl-number)" },
  { tag: tags.comment, color: "var(--vl-comment)", fontStyle: "italic" },
  { tag: tags.docComment, color: "var(--vl-type)" },
  { tag: tags.operator, color: "var(--vl-operator)" },
  { tag: [tags.bracket, tags.punctuation], color: "var(--vl-punctuation)" },
]))
