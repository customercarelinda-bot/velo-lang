import assert from "node:assert/strict"
import { test, after } from "node:test"
import { EditorState } from "@codemirror/state"
import { syntaxTree } from "@codemirror/language"
import { CompletionContext } from "@codemirror/autocomplete"
import { createServer } from "vite"

const server = await createServer({
  server: { middlewareMode: true, hmr: false },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
const { veloLanguage } = await server.ssrLoadModule("/src/editor-language.ts")
const { completions } = await server.ssrLoadModule("/src/editor.ts")
const lex = doc => syntaxTree(EditorState.create({ doc, extensions: [veloLanguage] })).toString()

test("VeloPlay highlights game types, named colors, input and sound presets", () => {
  assert.equal(lex("@game"), "Document(gameAnnotation)")
  assert.equal(lex("@gameplay"), "Document(annotation)")
  for (const name of ["Mesh", "Vec2", "Vec3", "Rect", "Sound", "Canvas", "Camera3D", "NetServer", "TileMap"]) {
    assert.match(lex(name+"()"), /Document\(typeName,/)
  }
  for (const constant of ["Color.LightGray", "Key.Space", "Mouse.Left", "Wave.Noise"]) {
    assert.equal(lex(constant), "Document(typeName,punctuation,constantName)")
  }
  assert.equal(lex("sfx.coin"), "Document(typeName,punctuation,functionName)")
  assert.equal(lex("sfx.unlisted"), "Document(typeName,punctuation,propertyName)")
  assert.equal(lex("# @game"), "Document(lineComment)")
  assert.equal(lex('"sfx.coin()"'), "Document(string)")
})

test("typing @ triggers the server and accepts @game without repeating the marker", async () => {
  const expanded = 'game(title: "VeloPlay", width: 960, height: 540)'
  for (const doc of ["@", "@ga"]) {
    const state = EditorState.create({ doc })
    const source = completions({ query: async (method, text, pos) => {
      assert.equal(method, "completion")
      assert.equal(pos, doc.length)
      return [{ label: "@game", insertText: expanded, filterText: "game" }]
    } })
    const { from, options } = await source(new CompletionContext(state, doc.length, false))
    assert.equal(options[0].label, "game")
    assert.equal(options[0].displayLabel, "@game")
    assert.equal(doc.slice(0, from) + options[0].apply, "@" + expanded)
  }
})
