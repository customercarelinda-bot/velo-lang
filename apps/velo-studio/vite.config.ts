import { defineConfig } from "vite"
import { fileURLToPath } from "node:url"
import { readdirSync, readFileSync } from "node:fs"

// Bake only public names into the editor, keeping the runtime and Velo
// source out of the UI bundle. Completions/signatures come from velo-lsp.
const gameDir = new URL("../../stdlib/game/", import.meta.url)
const gameSources = readdirSync(gameDir).filter(file => file.endsWith(".vl"))
  .sort().map(file => readFileSync(new URL(file, gameDir), "utf8")).join("\n")
const gameTypes = [...gameSources.matchAll(/^pub (?:type|enum|struct|class) (\w+)/gm)].map(m => m[1])
const gameConstants = [...gameSources.matchAll(/^pub const (\w+)_(\w+)\b/gm)].map(m => m[1] + "." + m[2])
const gameSfx = [...gameSources.matchAll(/^pub fn sfx_(\w+)\(/gm)].map(m => m[1])

// The pinned Lucide package publishes ESM beneath lucide/src.
export default defineConfig({
  define: {
    __STUDIO_VERSION__: JSON.stringify(JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")).version),
    __VELO_GAME_TYPES__: JSON.stringify([...gameTypes, "Circle", "Rect", "Polygon"]),
    __VELO_GAME_CONSTANTS__: JSON.stringify(gameConstants),
    __VELO_GAME_SFX__: JSON.stringify(gameSfx),
  },
  resolve:{ alias:[{ find:/^lucide$/,replacement:fileURLToPath(new URL("./node_modules/lucide/dist/esm/lucide/src/lucide.js", import.meta.url)) }] }
})
