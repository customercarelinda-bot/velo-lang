import { defineConfig } from "vite"
import { resolve } from "node:path"
import { cpSync, readFileSync } from "node:fs"

import { benchmarkName, readRelease, releaseHtml } from "./scripts/release.mjs"

let release: ReturnType<typeof readRelease>
export default defineConfig({
  preview: { headers: { "Content-Security-Policy": readFileSync("public/_headers","utf8").match(/Content-Security-Policy: (.+)/)![1] } },
  resolve:{alias:[{find:/^lucide$/,replacement:resolve("node_modules/lucide/dist/esm/lucide/src/lucide.js")}]},
  // Copy only this release. Local caches may still contain superseded installers.
  plugins:[{
    name:"velo-release-links",
    transformIndexHtml:{
      order:"pre",
      handler(html){ return releaseHtml(html, release ??= readRelease()) }
    }
  },{
    name:"velo-verified-assets",
    apply:"build",
    writeBundle({dir}){
      if(!dir) throw Error("Missing site output directory")
      const assets=["_headers","_redirects","brand","games","docs","reference","lessons",
        "cpp.svg","python.svg","studio.jpg","benchmarks/v5_results.json","benchmarks/"+benchmarkName]
      for(const asset of assets) cpSync(resolve("public",asset),resolve(dir,asset),{recursive:true})
    }
  }],
  build:{copyPublicDir:false,rollupOptions:{input:{
    home:resolve("index.html"),learn:resolve("learn/index.html"),play:resolve("play/index.html"),
    gameGuide:resolve("gamedev/index.html"),legacyGameGuide:resolve("learn/game/index.html")
  }}}
})
