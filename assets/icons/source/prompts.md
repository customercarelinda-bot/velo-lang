# Velo 图标生成记录

主徽标、文件图标和横幅由 `imagegen` 技能的内置图像生成工具依次生成。主徽标定稿以第一轮结果为参考，文件图标和横幅分别以主徽标定稿为参考。两张透明原图经 [Rust 导出工具](../../../crates/velo-cli/examples/export_icons.rs) 居中裁剪并规范到 1024 × 1024。横幅保留生成尺寸 2172 × 724。SVG 根据文件图标手绘为五条纯色路径。

## 主徽标初稿

```text
Use case: logo-brand
Asset type: master mark for the Velo programming language. One square 1024 x 1024 transparent PNG.
Create a distinctive, beautifully economical and perfectly legible V emblem. A point-up, vertically sided beveled hexagonal shield, bold cobalt blue to electric cyan metallic edge with crisp angular planes, encloses a deep midnight-blue enamel face. Within it a single large, striking uppercase V flows from TWO broad interlaced aerodynamic folded ribbons. The left stroke is brilliant glacial white shading to cyan with a cobalt underfold. The longer rising right stroke is luminous amber-gold to warm yellow, sharply swept upwards. They cross and tuck ONCE at the tapered lower vertex. A confident, unmistakable open V silhouette with a generous triangular negative space, the gesture of a lightning bolt and two sweeping wings suggested purely by the cuts of the two ribbons. The V fills the inner face and the tips meet the shoulders of the shield. Keep forms bold and recognizable at 16px. Flat geometric vector tech logo, head-on orthographic view, extremely clean precise hard edges, restrained gradient planes, no textures, no fine lines. Aim for an original, enduring programming language identity. Center it optically, fit complete mark in 91% of canvas height with clear padding. The navy face is opaque, the area outside the hexagon is genuinely transparent.
Only the emblem. No other text or letters, captions, stars, extra markings, flames, birds, actual feathers, thin outlines, mockups, extruded 3D, shadows or outer glow. No checkerboard.
```

## 主徽标定稿

```text
Use case: logo-brand
Image 1: edit target, first draft of the Velo programming language emblem.
Polish this mark into a distinctive final language logo. Keep the original symmetrical point-up angular hexagonal shield, crisp faceted cobalt-blue to cyan edge, deep navy opaque center, broad white-to-aqua LEFT arm and bright amber-gold RIGHT arm forming a single unmistakable letter V. Refine the two ribbon shapes to feel more aerodynamic and elegantly INTERWOVEN: have a gentle sweeping curvature through the left ribbon, cut one bold lightning step into its leading edge, and let it tuck under the curved, sharply tapered gold right ribbon in ONE obvious over-under fold in the lower third. Both top tips flare outward like fast, clean wing strokes to the same two shoulder points. Strong open V counterspace. Keep the art super-simple: large flat color planes and minimal controlled metal gradients; never turn it into extra stripes or hairlines. Avoid birds or actual feathers. Iconic at 16px.
Single straight-on flat vector-style emblem only. Deliver as a centered 1024x1024 square PNG with true transparent alpha outside the badge. Important: leave proportional clear margins around the complete badge, about 7% of canvas blank above and below the tips. Ensure a razor clean uninterrupted outer contour with no stray marks. No stray pixels, no shadows or glow, no text, no background.
```

## 文件图标

```text
Use case: logo-brand
Input image 1 is the approved Velo master mark. Generate its small-size companion icon for .vl files in a code editor. Preserve this exact brand silhouette and geometry and simplify it for 16x16 readability.
Create one front-facing flat vector emblem on a transparent square canvas. Use a clean angular point-up hexagon, wide vivid azure-blue outer rim, deep midnight navy opaque face, a very large heavy V formed of TWO ribbons, the left arm an icy electric cyan that curves into the lower point, the right arm a solid sunny amber-yellow sweeping up from the same point. Keep the signature single lightning notch on the inside of the left arm and a single blue underfold at the crossing. Aim for a larger slightly wider V than in the reference, bold broad strokes and large dark negative space. Use only 4-5 SOLID colors, sharp boundaries. Remove all facet shading, gloss, texture, gradients, tiny details and thin lines. This needs to read as two big color strokes from 3 meters away and work equally on white and dark gray. Completely clean hard outer contour. No page or paper shape, no letters or words besides the V itself, no text, neither .vl nor a label, no shadow or glow. Center evenly with the WHOLE hexagon in frame including all tips and 6% of the canvas height transparent above and below. Single 1024 x 1024 PNG, true transparent alpha outside.
```

## 仓库横幅

```text
Use case: logo-brand
Input Image 1: the approved Velo programming-language master emblem. Reproduce this exact logo as a locked brand asset in a wide repository masthead. Keep the hexagon proportions, deep navy face, cobalt-cyan bezel, left icy cyan wing with its lightning notch and right golden swoop, the crossing and all folds.
One wide, horizontal 3:1 landscape banner, 2304 x 768, full bleed. A considered, minimal technology brand header. In the middle place one perfectly balanced HORIZONTAL logo lockup: emblem on the left and the single word "Velo" to its right with a clean breathing gap. Together they are centered as a unit, with plenty of negative space both above and below. Emblem height about 60% of the banner height. The wordmark in large, crisp, confident white custom geometric sans, gently forward leaning with distinctive angular terminals and a perfectly round o, polished developer-tool branding. Exact text "Velo" (uppercase V, lowercase e l o). Word height about two thirds the emblem height. No other characters or text of any kind.
Background: a beautifully restrained ink navy to near-black blue gradient field. An oversized sweep of two or three subtly layered, clean, long tapered cobalt and dark electric blue folded ribbon arcs rises at the far left and far right edges only, echoing the emblem's wing contours and hinting at motion, with one tiny amber rim accent. Keep decoration understated and away from the central lockup. Contemporary vector illustration, extremely smooth shapes, pristine color. No code, no subtitle, no tag line, no border, no stars, neon, flares, grids or complex patterns. No 3D extrusion, drop shadow or mockup.
```
