# 图像、表格、ZIP 与 PDF

这五个模块适用于原生 JIT 和 AOT。下表的每个示例都会创建临时文件，读回结果并执行断言。可以直接运行，也可以用 `velo test` 单独执行。

| 任务 | 可运行示例 | 接口声明 |
| --- | --- | --- |
| 生成精灵图集、缩略图和 Windows 图标 | [img.vl](../examples/stdlib_tests/img.vl) | [std.img](img.vl) |
| 把怪物配置表读成结构体列表 | [csv.vl](../examples/stdlib_tests/csv.vl) | [std.csv](csv.vl) |
| 按工作表名称读取技能数值 | [excel.vl](../examples/stdlib_tests/excel.vl) | [std.excel](excel.vl) |
| 压缩关卡目录，按名称读取文本和音频字节 | [zip.vl](../examples/stdlib_tests/zip.vl) | [std.zip](zip.vl) |
| 生成中英文手册，检查页数和文字 | [pdf.vl](../examples/stdlib_tests/pdf.vl) | [std.pdf](pdf.vl) |

## 图像和精灵图集

从 `std.img` 导入 `Image` 和 `hex`。图像坐标原点位于左上角，颜色按 `0xRRGGBBAA` 排列。末字节为透明度，`00` 全透明，`FF` 不透明。`hex` 支持三、四、六、八位十六进制，省略透明度时默认为不透明。

- `Image.new` 默认生成透明画布。`Image.open` 和 `save` 支持 PNG、JPEG、WebP、GIF 和 BMP，保存格式由扩展名决定。GIF 读取首帧，JPEG 不保留透明度。`Image.from_svg` 把自包含 SVG 渲染到指定宽高，不读取外部链接文件。
- **链式编辑会修改原图**。需要原图和缩略图时先调用 `copy()`。副本在修改前共享像素。`resize` 默认用 Lanczos，像素画可选 `nearest`。`thumbnail` 等比缩小，不放大。正角度顺时针旋转，非直角旋转保留原画布大小。
- `draw_text` 使用像素坐标和字号，默认使用仓库内的[得意黑及其许可](../crates/velo-game/assets/fonts/)，也可传入字体文件路径。`get_pixel` 与 `set_pixel` 使用同一 RGBA 编码。
- `remove_color` 分别比较 RGB 三个通道，三个差值都不超过容差时将透明度置零。`split_grid` 要求原图尺寸可被列数和行数整除，按从左到右、从上到下的顺序返回子图。
- `Image.pack_spritesheet` 接收尺寸可以不同的图片和像素间距，返回图集。保存 `atlas.png` 时还会写入同目录的 `atlas.json`，也可从 `frames_json()` 直接取得。顶层记录 `width`、`height`、`padding` 和 `frames`。每帧的 `index` 对应输入顺序，`x, y, w, h` 给出不含间距的像素矩形。改变图集几何布局后需重新打包。
- `save_ico` 接收互不重复的边长列表，每个值在 1 到 256 之间。每帧都是方形 PNG。

单边上限为 16,384 像素，整幅上限为 67,108,864 像素。处理用户选择的文件时，可用 `try_open`、`try_from_svg`、`try_save`、`try_save_ico` 取得可匹配的 `Result`。

## CSV 和 Excel

`csv.write` 与 `excel.write_sheet` 接受 `Vec[Vec[String]]`。首行是唯一、非空的列名，其余各行应与表头等宽。CSV 使用 UTF-8，字段中的逗号、双引号和换行会自动转义。Excel 写入会创建或替换整个 XLSX 文件，生成一张指定名称的工作表。按文本写入可保留前导零，也会把以等号开头的内容保存为原文。

`csv.read` 与 `excel.read_sheet` 返回只读的 `std.csv.Table`。第 0 行是表头之后的首条记录。`len` 不含表头。`headers`、`row`、`column` 和 `get` 返回原始文本，数值与布尔列可用 `int_at`、`uint_at`、`float_at`、`bool_at`。布尔值支持大小写不敏感的 true、false 以及 1、0。

对于固定格式的配置表，`csv.read_as[T]`、`excel.read_sheet_as[T]` 直接返回 `Vec[T]`，已有表格也可使用 `csv.rows_as[T]`。字段名与列名精确匹配，文件列顺序不影响结果，多余的列会忽略。编译器只接受字段为 `String`、`Int`、`UInt`、`Float` 或 `Bool` 的普通数据结构体。嵌套容器、资源句柄、借用字段和带析构器的类型会在编译时被拒绝。

直接调用在缺列或单元格转换失败时会终止执行。若需报告坏数据后继续处理，使用 `try_read` 或 `try_read_sheet` 并通过 `try_get` 逐项检查。写入也提供 `try_write` 和 `try_write_sheet`。

## ZIP 归档

`zip.compress` 打包源目录中的内容，保留空目录。输出 ZIP 须放在源目录之外。读取时使用以斜杠分隔的相对路径。`read_entry` 返回 UTF-8 文本，`read_bytes` 返回取值 0 到 255 的整数列表，单条上限 64 MiB。

`zip.extract` 适合解压到新目录，拒绝越界路径、符号链接和文件覆盖。最多允许 100,000 条记录和 4 GiB 解压数据。遇到写入错误时，先前写好的文件可能仍留在输出目录。所有 ZIP 操作返回 `Result`。

## PDF 文档

从 `std.pdf` 导入 `PdfDoc`。创建后先 `add_page`，再对当前页 `draw_text`，最后 `save`。页面默认 595 × 842 点。坐标从左下角算起，纵坐标指向文字基线。可显式换行，长行需要自行排版。中文使用嵌入字体，不支持的字形会在保存时返回错误。

`pdf.page_count` 返回页数，`pdf.extract_text` 按页提取现有文本层。扫描图片需要另做 OCR。保存、计数与提取均返回 `Result`。

## 在仓库根目录验证

```sh
cargo test --locked -p velo-ext
cargo run --locked -p velo-cli -- test examples/stdlib_tests/img.vl
cargo test --locked -p velo-cli --test stdlib
```

最后一条命令检查标准库声明和运行时符号的参数数量，再分别通过 JIT 和静态链接的独立程序运行每个模块示例。
