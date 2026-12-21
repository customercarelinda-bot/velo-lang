# Velo 5.0 游戏开发手册 · 从空目录到《天穹接力》

你要驾驶一架接星艇，在三条轨道间切换，接住九颗流星。第一波练移动，第二波开始，流星会看你站在哪条轨道，再决定要不要变轨。最后一波速度最快。打完后，游戏会记住你的最高分。

![《天穹接力》网页实机画面。第一颗流星得了 105 分，下一颗出现在左轨，接星艇仍在中轨。](../examples/games/masterclass_v5/preview.png)

**先玩一局**　打开[配套工程](../examples/games/masterclass_v5/)，在含 `velo.toml` 的目录执行 `velo run .`。按空格或点画面开始，按数字键 `1`、`2`、`3` 或直接点轨道换位。等流星中心过金线，再去它要落下的那一轨。接住时闪绿圈，漏掉时闪红圈。护盾可承受两次失误，第三次失误立即结束。结算后按空格或点按重开。

**从零做起**　按下列顺序保存六个独立程序。前五个是制作或检查工具，最后一个是游戏入口。每个程序都有自己的 `main`，不要把它们拼到一起。所有命令均以工程根目录为工作目录，使用 Velo 5.0.0。

| 步骤 | 保存到 | 完成标志 |
| --- | --- | --- |
| [建工程](#project) | `velo.toml` | 配好入口、素材与工具目录 |
| [画精灵](#art) | `tools/art.vl` | 生成 PNG 图集和 Windows 图标 |
| [试飞](#bay) | `tools/bay.vl` | 看见两帧精灵和中文，120 帧后退出 |
| [排波次](#chart) | `tools/chart.vl` | 9 条记录按列名读回，范围检查通过 |
| [给流星决策能力](#brain) | `tools/brain.vl` | 同时验证直落、变轨两条路线 |
| [跨局保存](#record) | `tools/record.vl` | 写两代分数，回滚后取回第一代 |
| [组装游戏](#game) | `src/main.vl` | 能玩、能重开、重启后仍有纪录 |
| [测试和发布](#release) | `dist/` | 在空目录和浏览器加载发布包 |

<a id="project"></a>

## 1. 建工程，分清制作工具和运行时

先用 `velo --version` 确认版本。下面的 PowerShell 命令在一个新的目录中创建工程。

```powershell
New-Item -ItemType Directory -Path SkyRelay
Set-Location SkyRelay
New-Item -ItemType Directory -Path src,tools,assets
```

将以下内容保存为根目录的 [velo.toml](../examples/games/masterclass_v5/velo.toml)。Windows 资源管理器若隐藏了扩展名，请确认文件没有多出 `.txt`。

```toml
[package]
name = "SkyRelay"
version = "1.0.0"
entry = "src/main.vl"
```

使用 [Velo Studio 5](../apps/velo-studio/README.md) 时，也可以按 `Ctrl+Shift+N`，选择「2D 动作」，另建名为 `SkyRelay` 的空白练习工程。保留向导生成的工程结构，补上 `tools/`。本课会替换示例入口和 `app.ico`，请勿在已有作品上练习。向导附送的素材可保留，打包时它们也会进入资源包。

这里有一道重要的分工。制作用的 Velo 程序在开发机上执行，负责读写文件、绘图、检查数值。玩家运行的游戏只需读取 `assets/` 中的成品，调用存档接口写入自己的数据。这样，网页端也能沿用同一份游戏代码。

<a id="art"></a>

## 2. 用 std.img 做一张能拆成两帧的图集

画布坐标从左上角开始，向右增加 x，向下增加 y。每帧 64 × 64 像素，第一帧是接星艇，第二帧是流星。用透明画布叠出图案，最后贴到 128 × 64 的长条上。颜色按 `0xRRGGBBAA` 排列，最后一字节控制透明度。

[tools/art.vl](../examples/games/masterclass_v5/tools/art.vl) 逐行加宽短矩形，画出有阶梯边缘的机翼。画流星时先铺大光晕，再盖实心圆和亮核。注意绘制顺序，后画的像素会覆盖或混合先前的颜色。

<!-- group: game -->
<!-- expect: atlas 128x64 -->
```vl
import std.fs
from std.img import Image
from std.test import assert

fn main():
    try:
        fs.create_dir_all("assets")?
    catch reason:
        print(reason)
        assert(false)
    let pilot = Image.new(64, 64)
    for i in 0..12:
        pilot.draw_rect(30 - i * 2, 5 + i * 4, 4 + i * 4, 4, 0x64EBDAFF)
    pilot.draw_rect(25, 28, 14, 21, 0x174874FF)
    pilot.draw_rect(29, 24, 6, 13, 0xFFFFFFFF)
    pilot.draw_rect(28, 53, 8, 7, 0xFFCB68FF)
    let star = Image.new(64, 64)
    star.draw_circle(32, 32, 27, 0xFF574B66)
    star.draw_circle(32, 32, 20, 0xFF8052FF)
    for i in 0..12:
        star.draw_rect(30 - i, 13 + i, 4 + i * 2, 38 - i * 2, 0xFFF3BFFF)
    let atlas = Image.new(128, 64)
    atlas.paste(pilot, 0, 0).paste(star, 64, 0).save("assets/sky.png")
    let badge = Image.new(64, 64, 0x101936FF).paste(pilot, 0, 0)
    badge.save_ico("app.ico", [16, 32, 48, 64])
    let check = Image.open("assets/sky.png")
    assert(check.width() == 128 and check.height() == 64)
    assert(check.get_pixel(96, 32) == 0xFFF3BFFF)
    print(f"atlas {check.width()}x{check.height()}")
```

执行 `velo run tools/art.vl`，输出应为 `atlas 128x64`。打开 `assets/sky.png` 检查两张图的边缘。最后一条像素断言取第二帧的中心，横坐标是左侧一帧的宽度加 32。只检查图片宽高，发现不了两帧贴反的错误。

`Image` 的多数编辑方法会原地修改图像，返回同一图像句柄。如果需要从原画裁剪多个版本，应先用 `copy()` 建立副本。图标带独立的深色底，在文件管理器里也能看清。它位于工程根目录，供 Windows 打包时使用。

<a id="bay"></a>

## 3. 用 std.game 检查窗口、图集与坐标

先确认窗口与图集配合正确，再做敌人。运行 [tools/bay.vl](../examples/games/masterclass_v5/tools/bay.vl) 时，艇在下，星在上。图集切成两列一行，编号从 0 开始。

<!-- group: game -->
<!-- expect: frames 120 -->
```vl
from std.game import Window, SpriteSheet, Key, input

fn main():
    let w = Window.open("Flight Check", width: 960, height: 540, fps: 60)
    defer:
        w.close()
    let g = w.canvas()
    let sheet = SpriteSheet.grid("assets/sky.png", 2, 1)
    var frames = 0
    while w.next_frame():
        if input.pressed(Key.Escape):
            return
        g.clear_color(0x080F27FF)
        g.frame(sheet, 0, 448.0, 376.0, 64.0, 64.0)
        g.frame(sheet, 1, 448.0, 68.0, 64.0, 64.0)
        g.text("飞行检查    /    1   2   3", 372.0, 258.0, 20.0)
        w.present()
        frames = frames + 1
        if frames == 120:
            print(f"frames {frames}")
            break
```

执行 `velo run tools/bay.vl`。不提前关闭时输出 `frames 120`。在桌面按 Esc 可提前结束。观察三个细节。

1. `Window.open` 建立 960 × 540 的逻辑画面。改变窗口比例，画面仍应等比居中。游戏输入用引擎返回的逻辑坐标，无需再乘 DPI 倍率。
2. `next_frame()` 更新输入和时钟，`present()` 提交本帧。把纹理加载放在循环之前。图集由窗口会话持有到关闭，`defer` 让提前返回也能关窗。
3. `g.frame` 默认以左上角定位。要把 64 像素宽的艇放在画面正中，左边缘是 480 − 32，也就是 448。若精灵偏了半个身位，先查锚点。

<a id="chart"></a>

## 4. 用 std.csv 把波次变成能调整的数据

一行代表一颗流星，每三行构成一波。表里从 0 开始编号，因此数字键 1 控制表里的 0 号轨。

| 列 | 含义 | 本课约定 |
| --- | --- | --- |
| `lane` | 出生轨道 | 0 为左，1 为中，2 为右 |
| `shift` | 被拦截时的变轨方向 | −1 左移，0 直行，1 右移，变轨后仍须在场内 |
| `speed` | 每秒沿纵轴移动的逻辑像素 | 100 到 320，越大反应时间越短 |

将下段保存为 [tools/chart.vl](../examples/games/masterclass_v5/tools/chart.vl)。`csv.write` 接受包含表头的字符串行，`csv.read_as[Drop]` 按字段名解析到结构体。类型正确只说明值可以读出来，轨道是否越界还要单独检查。

<!-- group: game -->
<!-- expect: waves 3 -->
```vl
import std.csv
import std.fs
from std.test import assert

struct Drop:
    lane: Int
    shift: Int
    speed: Float

fn main():
    assert(fs.is_dir("assets"))
    let rows = [["lane", "shift", "speed"],
                ["1", "0", "165"], ["0", "0", "185"], ["2", "0", "200"],
                ["2", "-1", "190"], ["0", "1", "200"], ["1", "1", "215"],
                ["1", "-1", "245"], ["2", "-1", "260"], ["0", "1", "280"]]
    csv.write("assets/chart.csv", rows)
    let drops = csv.read_as[Drop]("assets/chart.csv")
    assert(drops.len() == 9)
    for d in drops:
        assert(0 <= d.lane < 3 and -1 <= d.shift <= 1)
        assert(0 <= d.lane + d.shift < 3)
        assert(100.0 <= d.speed <= 320.0)
    print(f"waves {drops.len() / 3}")
```

执行 `velo run tools/chart.vl`，检查输出 `waves 3`，再点开 [assets/chart.csv](../examples/games/masterclass_v5/assets/chart.csv)。第一波没有变轨，第二波埋伏，第三波加速。最后一颗的速度是 280，过金线后还有 200 像素，留给玩家的时间约为 0.71 秒。

**这个脚本会重写关卡表。** 调参时，可以修改脚本中的行再运行。若用表格编辑器直接修改 CSV，请保存为 UTF-8，保留三个列名，备份修改后再运行生成器。游戏启动时只读取关卡表。

<a id="brain"></a>

## 5. 用 std.ai 控制流星何时变轨

每颗流星只在越过金线时观察玩家一次。若每帧观察，玩家刚追过去，流星又躲开，游戏会出现无法预判的反复横跳。给每颗星一个有限状态机，就能把这个决定固定下来。

| 当前状态 | 事件 | 新状态 | 游戏中的效果 |
| --- | --- | --- | --- |
| `fall` | `blocked` | `swerve` | 玩家守在出生轨且允许变轨，向旁边滑动 |
| `fall` | `clear` | `dive` | 直接锁定出生轨 |
| `swerve` | `aligned` | `dive` | 到达新轨后直落 |

[tools/brain.vl](../examples/games/masterclass_v5/tools/brain.vl) 在开窗口前单独验证决策。第一条断言还检查了没有登记的事件会保持原状态。每次 `brain()` 都创建新的机器，改变其中一个不会影响另一个。

<!-- group: game -->
<!-- expect: routes dive dive -->
```vl
from std.ai import FSM
from std.test import assert

fn brain() -> FSM:
    let f = FSM.new("fall")
    f.on("fall", "blocked", "swerve").on("fall", "clear", "dive")
    f.on("swerve", "aligned", "dive")
    return f

fn main():
    let a = brain()
    let b = brain()
    assert(a.send("aligned") == "fall")
    assert(a.send("blocked") == "swerve")
    assert(b.state() == "fall")
    assert(a.send("aligned") == "dive")
    assert(b.send("clear") == "dive")
    print(f"routes {a.state()} {b.state()}")
```

执行 `velo run tools/brain.vl`，应得到 `routes dive dive`。两条路线终点相同，但第一条经过变轨，第二条直接俯冲。游戏会用状态来决定绘制时的横坐标。

<a id="record"></a>

## 6. 用 std.save 保存和恢复纪录

最高分只需一个 `Int`。第一次进入游戏时没有存档，`load_or` 可以给出 0。若需要区分文件缺失、格式不匹配和读取失败，请用 `load[Int]` 并处理 `Result`。

从工程根目录运行 [tools/record.vl](../examples/games/masterclass_v5/tools/record.vl)，用连续两次写入练习恢复。程序会自行创建临时目录，并在退出前清理本次创建的文件和目录。

<!-- group: game -->
<!-- expect: record 215 rollback 105 -->
```vl
from std.save import SaveFile
from std.test import assert
import std.fs

fn main():
    try:
        let dir = fs.make_temp_dir()?
        let file = SaveFile.path("training", dir)?
        defer:
            fs.remove_file(file)
            fs.remove_file(file + ".bak")
            fs.remove_dir(dir)
        assert(SaveFile.load_or("training", 0, directory: dir) == 0)
        SaveFile.save("training", 105, directory: dir)?
        SaveFile.save("training", 215, directory: dir)?
        let best = SaveFile.load[Int]("training", directory: dir)?
        assert(best == 215)
        SaveFile.rollback("training", directory: dir)?
        let old = SaveFile.load[Int]("training", directory: dir)?
        assert(old == 105)
        print(f"record {best} rollback {old}")
    catch reason:
        print(reason)
        assert(false)
```

执行 `velo run tools/record.vl`，应得到 `record 215 rollback 105`。第一次存下 105，第二代存下 215，回滚到上一代才会重新得到 105。游戏在每局结束且刷新纪录时写一次，避免每帧都访问磁盘或浏览器存储。

- Windows 默认路径跟随进程名。开发时 `velo run` 和发布后 `SkyRelay.exe` 可能读到不同的存档。测试时可把 `VELO_SAVE_DIR` 设为专用绝对目录。
- 网页使用浏览器 `localStorage`，同一站点下还会按游戏路径区分。域名、端口或目录变化可能导致找不到之前的纪录。写入被拒绝时，游戏会保留本次运行中的最佳成绩，并在屏幕上提示失败。
- 桌面和网页各自保存，没有云同步。更改存档类型时，保留旧槽位的读取逻辑，成功迁移后再写入新槽位。

<a id="game"></a>

## 7. 组装完整游戏

### 7.1 从流星的视角读规则

设想第四颗星从右轨出发。它在高度 98 出现，沿纵轴移动。若到达 220 时玩家已在右轨，它就朝中轨滑动，到 300 时完成横移。如果玩家还在中轨，它会一直沿右轨落下。无论哪种情况，碰撞只在 420 处判断一次。

| 逻辑坐标 | 谁负责 | 关键判断 |
| --- | --- | --- |
| 98 | `begin` 或上一次结算 | 从下一条记录取出生轨，创建新状态机 |
| 220 | `advance` | 检查玩家、锁定目标轨道，发出状态机事件 |
| 220 至 300 | `draw` | 按已走距离占 80 像素的比例平滑横移 |
| 420 | `advance` | 先扣血或加分，再判断失败、胜利或生成下一颗 |

这四个位置把三个常见问题分开了。

- **避免穿线。** 每帧位移是速度乘以本帧秒数。帧间隔不同，坐标可能直接从 419 跳到 423，所以判断是否到达或越过终点。单步时间封顶 0.05 秒，即使最高速度每次也只前进 16 像素。长时间卡顿时会放慢模拟。
- **避免重复计分。** 到达终点后马上切换状态，或者把下一颗移回起点。结算画面只绘制，不再推进战斗。最后一颗若耗光护盾，优先判负。
- **避免画面影响判定。** 变轨起点和目标决定横坐标，动画只读游戏状态。得分只取决于流星落地那一刻的轨道，和精灵透明边缘无关。

### 7.2 把入口文件放对地方

把下面的完整程序保存为 [src/main.vl](../examples/games/masterclass_v5/src/main.vl)。它重用了前面验证过的结构体和状态机。建议先浏览 `Round` 的字段，再从末尾的 `main` 看每一帧如何调用 `control`、`advance` 和 `draw`。程序还带有无窗口测试，正常打开游戏时由玩家控制。

<!-- group: game -->
<!-- expect: won 1125 lives 3\nlost 0 lives 0 -->
```vl
from std.game import Window, Canvas, SpriteSheet, Key, Mouse, input, time
from std.game.audio import sfx
from std.ai import FSM
from std.save import SaveFile
from std.os import env_or
from std.test import assert
import std.csv

struct Drop:
    lane: Int
    shift: Int
    speed: Float

class Round:
    index: Int
    player: Int
    target: Int
    y: Float
    lives: Int
    combo: Int
    points: Int
    ai: FSM
    stage: String
    flash: Float

fn brain() -> FSM:
    let f = FSM.new("fall")
    f.on("fall", "blocked", "swerve").on("fall", "clear", "dive")
    f.on("swerve", "aligned", "dive")
    return f

fn begin(first: Drop) -> Round:
    return Round(0, 1, first.lane, 98.0, 3, 0, 0, brain(), "play", 0.0)

fn advance(mut r: Round, chart: Vec[Drop], dt: Float):
    let d = chart[r.index]
    r.flash = max(0.0, r.flash - dt)
    r.y = r.y + d.speed * dt
    if r.ai.state() == "fall" and r.y >= 220.0:
        if r.player == d.lane and d.shift != 0:
            r.ai.send("blocked")
            r.target = d.lane + d.shift
        else:
            r.ai.send("clear")
    if r.ai.state() == "swerve" and r.y >= 300.0:
        r.ai.send("aligned")
    if r.y < 420.0:
        return
    if r.player == r.target:
        r.combo = r.combo + 1
        r.points = r.points + 100 + 5 * r.combo
        sfx.coin()
    else:
        r.lives = r.lives - 1
        r.combo = 0
        sfx.hit()
    r.flash = 0.25
    if r.lives == 0:
        r.stage = "lost"
    elif r.index + 1 == chart.len():
        r.stage = "won"
    else:
        r.index = r.index + 1
        r.target = chart[r.index].lane
        r.y = 98.0
        r.ai = brain()

fn center(lane: Int) -> Float:
    if lane == 0:
        return 140.0
    if lane == 1:
        return 324.0
    return 508.0

fn control(mut r: Round):
    let p = input.mouse_pos()
    for i in 0..3:
        if input.pressed(Key.Digit1 + i):
            r.player = i
        if input.mouse_pressed(Mouse.Left) and 74.0 <= p.y < 486.0:
            if center(i) - 92.0 <= p.x < center(i) + 92.0:
                r.player = i

fn store_best(slot: String, points: Int) -> Bool:
    match SaveFile.save(slot, points):
        case Ok(_):
            return true
        case Err(_):
            return false

fn draw(g: Canvas, art: SpriteSheet, r: Round, chart: Vec[Drop], best: Int, saved: Bool):
    let mint = 0x6FEBD7FF
    let amber = 0xFFBE67FF
    g.clear_color(0x080F27FF)
    g.text("SKY  RELAY    /    天穹接力", 48.0, 22.0, 26.0, mint)
    g.text(f"波次   {r.index / 3 + 1} / {chart.len() / 3}", 454.0, 29.0, 20.0)
    for i in 0..3:
        let x = center(i)
        var color = 0x141F41FF
        if r.player == i:
            color = 0x153953FF
        g.round_rect(x - 88.0, 74.0, 176.0, 412.0, 12.0, color)
        g.text(f"{i + 1}", x - 7.0, 451.0, 22.0)
        var tick = 100.0
        for j in 0..10:
            g.circle(x - 74.0, tick, 2.0, 0x93ABC766)
            tick = tick + 38.0
    g.line(54.0, 220.0, 594.0, 220.0, 0xFFBE6788, 2.0)
    g.line(54.0, 420.0, 594.0, 420.0, 0x6FEBD788, 2.0)
    let px = center(r.player)
    g.round_rect(px - 74.0, 416.0, 148.0, 8.0, 4.0, mint)
    g.frame(art, 0, px - 32.0, 381.0, 64.0, 64.0)
    if r.flash > 0.0:
        var ring = mint
        if r.combo == 0:
            ring = 0xFF635AFF
        g.circle(px, 420.0, 68.0 - 140.0 * r.flash, ring, stroke: 4.0)
    if r.stage == "play":
        var x = center(r.target)
        if r.ai.state() == "swerve":
            let origin = center(chart[r.index].lane)
            x = origin + (x - origin) * (r.y - 220.0) / 80.0
        g.line(x, r.y - 30.0, x, r.y, 0xFC814646, 12.0)
        g.frame(art, 1, x - 28.0, r.y - 28.0, 56.0, 56.0)
    g.round_rect(628.0, 74.0, 284.0, 412.0, 14.0, 0x141F41FF)
    g.text("本局得分", 655.0, 104.0, 18.0, mint)
    g.text(f"{r.points}", 652.0, 132.0, 44.0)
    g.text(f"最佳   {best}", 655.0, 199.0, 20.0, amber)
    g.text(f"护盾   {r.lives}     连击   {r.combo}", 655.0, 240.0, 19.0)
    g.text("过金线时可能变轨", 655.0, 332.0, 19.0, amber)
    g.text("在绿线上接住流星", 655.0, 371.0, 19.0, mint)
    if not saved:
        g.text("纪录写入失败", 655.0, 429.0, 18.0, 0xFF917FFF)
    if r.stage != "play":
        var label = "天穹接力"
        if r.stage == "won":
            label = "守住了！"
        elif r.stage == "lost":
            label = "护盾耗尽"
        g.round_rect(102.0, 171.0, 444.0, 140.0, 18.0, 0x08122CFA)
        g.text(label, 254.0, 192.0, 34.0, amber)
        g.text("空格或点按开始新一局", 215.0, 256.0, 20.0)
    g.text("按 1 / 2 / 3 或点按轨道移动    ·    Esc 退出", 48.0, 501.0, 18.0)

@cfg(not(arch = "wasm32"))
fn automated() -> Bool:
    return env_or("VELOPLAY_HEADLESS", "") == "1"

@cfg(arch = "wasm32")
fn automated() -> Bool:
    return false

@cfg(not(arch = "wasm32"))
fn verify(r: Round, slot: String, trial: Int, saved: Bool, count: Int):
    let perfect = 100 * count + 5 * count * (count + 1) / 2
    assert(saved)
    if trial == 1:
        assert(r.stage == "won" and r.points == perfect and r.lives == 3)
    else:
        assert(r.stage == "lost" and r.points == 0 and r.lives == 0)
    assert(SaveFile.load_or(slot, -1) == perfect)
    print(f"{r.stage} {r.points} lives {r.lives}")

@cfg(arch = "wasm32")
fn verify(r: Round, slot: String, trial: Int, saved: Bool, count: Int):
    return

fn main():
    let window = Window.open("Sky Relay", width: 960, height: 540, fps: 0, vsync: true, resizable: true)
    defer:
        window.close()
    let g = window.canvas()
    let art = SpriteSheet.grid("assets/sky.png", 2, 1)
    let chart = csv.read_as[Drop]("assets/chart.csv")
    if chart.len() == 0 or chart.len() % 3 != 0:
        return
    for d in chart:
        if not (0 <= d.lane < 3 and -1 <= d.shift <= 1 and 0 <= d.lane + d.shift < 3):
            return
        if not (100.0 <= d.speed <= 320.0):
            return
    var slot = "skyrelay"
    var trial = 0
    var frames = 0
    var r = begin(chart[0])
    r.stage = "ready"
    if automated():
        slot = "skyrelay_test"
        trial = 1
        r.stage = "play"
    var best = SaveFile.load_or(slot, 0)
    if trial > 0:
        best = 0
    var saved = true
    while window.next_frame():
        if input.pressed(Key.Escape):
            break
        if r.stage != "play":
            if input.pressed(Key.Space) or input.mouse_pressed(Mouse.Left):
                r = begin(chart[0])
        else:
            if trial == 0:
                control(r)
                advance(r, chart, min(0.05, time.dt()))
            else:
                for tick in 0..12:
                    r.player = r.target
                    if trial == 2:
                        r.player = (r.target + 1) % 3
                    advance(r, chart, 1.0 / 60.0)
                    if r.stage != "play":
                        break
            if r.stage != "play" and r.points > best:
                best = r.points
                saved = store_best(slot, best)
        draw(g, art, r, chart, best, saved)
        window.present()
        if trial > 0:
            frames = frames + 1
            if r.stage != "play":
                verify(r, slot, trial, saved, chart.len())
                if trial == 2:
                    break
                trial = 2
                r = begin(chart[0])
            if frames >= 20 * (chart.len() + 3):
                break
```

### 7.3 试玩，检查状态有没有串到下一局

```powershell
velo check .
velo run .
```

在 Studio 里打开 `src/main.vl`，选择「JIT 秒运行」，按 F11。若想边玩边改，先打开闪电形状的热重载开关，再按 F11 启动，修改代码后按 `Ctrl+S`。命令行可以用 `velo run --hot-reload .`。手动替换开局读取的波次表后，重启项目能确保用到新表。

先让艇停在中轨，观察第一颗星。接住时有音效和绿色脉冲，分数变成 105。继续不动，接下来三颗都漏掉，第四颗落地时应出现“护盾耗尽”。重开后本局分数和连击清零，护盾恢复到 3，右侧最佳成绩仍保留。关闭并重新运行，检查纪录是否还在。

想拿满分时，先守住出生轨。看到横移就追过去，直落则原地等。每次接住加 100 分，再加当前连击数的 5 倍。连击从 1 开始，九连击应得 900 + 5 × 45 = **1,125 分**。中间漏掉一颗会清空连击，后面一颗又从 105 分开始。

### 7.4 用自动玩家复现两种结局

手工操作适合判断变轨是否看得清。改完碰撞和计分时，还可以运行一组输入策略固定的回归测试。以下命令在新的 PowerShell 子进程中生效，返回后父进程仍能正常开窗。

```powershell
pwsh -NoProfile -Command {
    $env:VELOPLAY_HEADLESS = '1'
    $env:VELOPLAY_AUDIO = 'silent'
    $env:VELO_SAVE_DIR = Join-Path $PWD 'target/qa-saves'
    velo run .
    exit $LASTEXITCODE
}
```

使用本课默认表格时，标准输出为以下两行。

```text
won 1125 lives 3
lost 0 lives 0
```

测试使用单独的 `skyrelay_test` 槽位。第一局每个模拟步都跟随当前目标，迫使所有可变轨流星变轨，再追到正确位置。第二局刻意让出目标轨，验证三次漏接后失败，且零分不会覆盖之前的纪录。两局都跑相同的结算和存档代码，每个渲染帧最多推进 12 个固定的 1/60 秒步长。帧数上限防止因改坏逻辑而一直等下去，**验收时同时比对退出码和两行输出**。

此测试不测图形帧率、键盘延迟或真实扬声器输出。它也不会在浏览器触发。网页端通过 `@cfg` 选择不读系统环境变量的实现，游戏保留单个 `Window.next_frame()` 主循环，方便浏览器每帧接回控制权。

<a id="release"></a>

## 8. 同一个工程，发布到 Windows 和网页

### 8.1 导出前核对

先确认素材是可运行的最新版本。图集或表格改动后，要重新打包。游戏按相对路径读取资源，发布时要保证文件名和大小写完全一致。只把可以分发的文件放进 `assets/`。本课工程只需要 `sky.png` 和 `chart.csv`，制作脚本和试玩截图留在外面。

使用完整的 Studio 5 工具链时，点「打包游戏」，分别选择「桌面 .exe」和「网页 .zip」。源码构建的工具链还需准备原生运行时及 `web-runtime/`，具体步骤见[打包与验收](GAME_BUNDLE.md#从源码构建发布工具)。从工程根目录执行的等价命令如下。

```powershell
velo bundle . --preset desktop
velo bundle . --preset itch-web
```

### 8.2 桌面版

在 Windows x64 上，第一条命令输出 `dist/desktop/SkyRelay.exe`。它使用根目录的 `app.ico` 和内嵌资源。将这个 EXE 单独复制到一个新建的空目录，离开源码目录后运行。完成一局再退出，重新打开核对纪录。若发行 Linux 版，请在目标系统使用同一桌面预设生成本机可执行文件。

桌面输出目录中混入无关文件时，预设可能拒绝写入。可通过 `-o` 选择新的输出目录，保留旧文件供对比。遇到启动失败，先找程序旁的 `crash_report.log`。写入受限时还可检查用户状态目录下的 `VeloPlay` 子目录。

### 8.3 网页版

第二条命令按清单中的包名输出 `dist/SkyRelay.zip`。Studio 的打包向导按工程目录命名。在 Studio 直接打开配套工程时，输出为 `dist/masterclass_v5.zip`，下方解压命令也要换成这个文件名。在 itch.io 新建 HTML 游戏项目时上传整个 ZIP，选择在页面内运行。若要使用全屏，嵌入页面需允许全屏。ZIP 根目录应直接包含这五个文件。

| 文件 | 职责 |
| --- | --- |
| `index.html` | 加载页面、进度、开始按钮和画布 |
| `game.wasm` | 用本工程入口编译的游戏逻辑 |
| `assets.vpak` | 图集与 CSV 打成的只读资源包 |
| `velo_play.js` | 浏览器与引擎之间的接口 |
| `velo_play_bg.wasm` | 图形、音频和游戏运行时 |

本地检查可以先执行以下命令解压并列出文件。选择一个尚不存在的目录，避免上一次的文件掩盖漏打包问题。

```powershell
Expand-Archive -LiteralPath dist/SkyRelay.zip -DestinationPath dist/site
Get-ChildItem dist/site -File
```

用静态 HTTP 服务把 `dist/site/` 作为站点根目录，浏览器打开它的本机地址。直接双击 HTML 可能被浏览器拦截本地文件读取。确保服务器对 `.wasm` 返回 `application/wasm`。第一次点击网页的“开始游戏”按钮加载画布并解锁音频，再点画布或按空格开始一局。

至少检查两种尺寸。桌面用键盘移动，窄屏用触摸切换左右轨，确认黑边不会把点击挤到相邻轨。遇到 WebGPU 初始化问题，可在网址后加 `?gl=1` 测试 WebGL2。用同一地址刷新页面，确认最佳成绩可以读回。

### 8.4 这份示例实际检查了什么

本版六个程序均通过本机 Velo 5.0.0 的 `check` 和 `run`。桌面发布程序在只有 EXE 的新目录里完成了两局无窗口测试。解压网页包后，桌面 WebGPU 与模拟触屏 WebGL2 均在本机 Chromium 中实际开始一局、触发四次声音事件并写入浏览器存档。两端内嵌的素材包逐字节相同。网页测试没有上传到第三方平台，也不涵盖真实手机的触摸延迟和音频驱动。

## 9. 按症状排查

| 症状 | 第一项检查 | 下一步 |
| --- | --- | --- |
| 找不到图片或表格 | 当前工作目录里有无 `assets/sky.png`、`assets/chart.csv` | 从含 `velo.toml` 的目录执行。若缺失，先运行对应生成器 |
| 游戏刚开始就返回 | 表格行数是否为正且是 3 的倍数 | 检查速度、轨道与偏移范围。本例遇到越界配置会提前返回 |
| 界面正常却无法操作 | 网页是否已点开局，键盘焦点是否在游戏画布 | 使用主键盘数字键，或直接点轨道内部 |
| 运行时没有窗口，直接输出两局结果 | 检查当前终端是否设置了 `VELOPLAY_HEADLESS=1` | 切回正常终端后再运行 |
| 变轨时瞬移 | 横向插值使用的起点是否仍为出生轨 | 保留 `chart[r.index].lane`，只更新 `r.target` |
| 剩余护盾显示负数 | 结算后是否还在推进 | 检查 `stage`，自动玩家的内层循环也要在结束后立即跳出 |
| 存档读取为 0 | 核对进程名、目录、网页地址、槽位与保存类型 | 改用 `SaveFile.load` 查看错误，先保留主文件和备份 |
| 网页导出提示缺少宿主函数 | 图片制作或文件写入代码是否被放进游戏入口 | 移回开发机工具，或像 `automated` 一样把平台专有调用放入对应的 `@cfg` 分支 |
| ZIP 解压后一直加载 | 检查五个文件、相对路径、HTTP 状态与 MIME | 查看浏览器控制台，确认游戏和网页运行时使用同一套工具链 |

## 10. 下一步，读懂《长夜守望》

把本课的一颗流星扩展到一群有各自状态的敌人时，可以按下面的顺序阅读 [《长夜守望》工程说明](../examples/games/velo_defender_5/README.md)和[入口源码](../examples/games/velo_defender_5/src/main.vl)。

1. **把一张表拆开。** 从 `read_rules` 找到关卡、塔、敌人、波次、道路和塔位六张表。先改第一波的间隔，观察可用于攒钱的时间如何变化。
2. **把轨道换成道路。** `start_level` 根据格子代价建图，用 `std.game.tilemap.Grid.find_path` 做 A* 寻路。每关共享路线，每个敌人用自己的 `std.ai.FSM` 决定行为。改路后，先检查起点到终点仍然连通。
3. **把一颗星扩展成大量对象。** 对照 `Bolt`、`Spark` 的 `@soa` 声明，读 `projectiles` 和 `particles` 的更新与回收。留意弹道保存的敌人索引，在子弹仍会追踪时不能随意重排目标数组。
4. **把整数纪录扩展成玩家资料。** 对照 `Profile`、`profile` 和 `store_profile`，加入解锁进度、货币、音量和语言。再看 `set_locale` 怎样在两份词表间切换。
5. **从几何图形过渡到原画图集。** [图集制作工具](../examples/games/velo_defender_5/tools/atlas.vl) 从原画裁出多个单元，处理透明边缘并缩放，再拼成 4 列 2 行。先核对索引，再替换画面里的精灵。

最后，保留一个不用手动操作就能通关的测试和一个应当失败的对照局。遇到“最后一波怎么也过不去”时，先让它们跑一遍，便能确定问题出在数据、规则还是实际操作。
