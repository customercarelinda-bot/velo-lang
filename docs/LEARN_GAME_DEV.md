# VeloPlay 游戏开发从入门到发布

做一个小实验。把下面的第一个程序保存成 `main.vl`，按 F11，移动鼠标。如果一颗琥珀色光点追着光标跑，你已经跑通了输入、绘制和帧循环。

使用 [Velo Studio 4.1.0](../dist/VeloStudio-Setup-4.1.0-x64.exe) 或仓库当前编译器。Studio 里可以从「文件」新建 2D 或 3D 游戏，直接替换 `src/main.vl`，每节都是独立程序。按 Esc 退出。也可以到 [VeloPlay 展厅](/play/) 先玩三款完整游戏，再回来看实现。

**关于自动验收**　正常游玩时不用设置任何环境变量。验证器会设置 `VELOPLAY_LESSON=1`，让程序执行确定的测试动作、检查结果并自行退出。示例中的 `assert` 会在结果不符合预期时报告错误。把示例改成自己的游戏时，可去掉专用于自动验收的分支。

## 第 1 步　10 行做出追光效果

`@game` 负责创建窗口和调度帧循环。每帧引擎会把当前画布作为参数交给 `draw`。先用深色清屏，再读鼠标位置画圆。最后两位十六进制数表示透明度，`FF` 完全不透明。

```velo
from std.os import env_or
from std.test import assert
@game(title: "追光", width: 640, height: 360, fps: 60)
fn draw(g: Canvas):
    g.clear_color(0x12213AFF)
    p = input.mouse_pos()
    g.circle(p.x, p.y, 18.0, 0xFFBC54FF)
    assert(std.game.width() == 640)
    if input.pressed(Key.Escape) or env_or("VELOPLAY_LESSON", "") == "1":
        std.game.request_close()
```

窗口左上角是原点，向右为 X 正方向，向下为 Y 正方向。修改半径 `18.0` 或颜色再按 F11，观察改动。

## 第 2 步　让光点移动并检测碰撞

现在用显式窗口循环。把速度写成每秒 260 像素，每帧位移乘以 `time.dt()`。按 D 向右、A 向左。圆形光点的边缘碰到蓝色门时出现「到站！」。

```velo
from std.game import Window, input, time, Key
from std.game.physics import Circle, Rect
from std.os import env_or
from std.test import assert

fn main():
    w = Window.open("进站", width: 640, height: 360)
    defer:
        w.close()
    g = w.canvas()
    gate = Rect(410.0, 100.0, 100.0, 160.0)
    test = env_or("VELOPLAY_LESSON", "") == "1"
    var x = 96.0
    while w.next_frame() and not input.pressed(Key.Escape):
        x = x + input.wasd().x * 260.0 * time.dt()
        if test:
            x = 399.0
        hit = Circle(x, 180.0, 16.0).hits(gate)
        g.clear_color(0x102039FF)
        g.rect(410.0, 100.0, 100.0, 160.0, 0x286EA4FF)
        g.circle(x, 180.0, 16.0, 0xFFD358FF)
        if hit:
            g.text("到站！", 425.0, 56.0, 22.0)
        w.present()
        if test:
            assert(hit and not Circle(96.0, 180.0, 16.0).hits(gate))
            break
```

`Circle` 的位置是圆心，`Rect` 从左上角开始。测试把圆心放在门外 11 像素，半径为 16，所以仍会相交。再用远处的圆检查没有误报。`defer` 确保离开函数时关闭窗口。

## 第 3 步　制作精灵图集，绘制中文

先在一张 128 × 64 的离屏纹理上画两幅不同的图。把它横向平分，每帧就占 64 × 64 像素。`Animator` 自动播放第一个动作，每秒切换四帧。

```velo
from std.game import Window, RenderTarget, SpriteSheet, Animator, Color, Key, input, time
from std.os import env_or
from std.test import assert

fn main():
    w = Window.open("双帧", width: 640, height: 360)
    defer:
        w.close()
    g = w.canvas()
    atlas = RenderTarget.new(128, 64)
    g.begin(atlas)
    g.clear_color(Color.Transparent)
    g.circle(32.0, 40.0, 16.0, 0xFBC54CFF)
    g.circle(96.0, 24.0, 18.0, 0x5ED6CEFF)
    g.end()
    sheet = SpriteSheet.from_texture(atlas.texture(), 2, 1)
    anim = Animator.new()
    anim.add("跳动", [0, 1], fps: 4.0)
    test = env_or("VELOPLAY_LESSON", "") == "1"
    while w.next_frame() and not input.pressed(Key.Escape):
        if test:
            anim.advance(0.26)
        else:
            anim.advance(time.dt())
        g.clear_color(0x102039FF)
        g.frame(sheet, anim.frame(), 256.0, 96.0, 128.0, 128.0)
        g.text("双帧动画", 270.0, 260.0, 24.0)
        w.present()
        if test:
            assert(anim.frame() == 1)
            break
```

`g.begin` 和 `g.end` 之间的笔画写入图集。回到窗口后，`g.frame` 取出其中一格并放大。动画从第 0 帧开始，前进 0.26 秒应到第 1 帧。中文标签使用内置回退字体。换自制素材时，可在 Studio 的「资产预览」检查图片与字体，确认每格尺寸一致。

## 第 4 步　不用音频文件也能演奏

按一次空格，先听一声明亮的拾取音，再听四个音符。这里用 `pressed` 读取按下的瞬间，长按不会每帧重复触发。三角波的音色比方波柔和。

```velo
from std.game import Window, input, Key
from std.game.audio import sfx, Wave
from std.os import env_or
from std.test import assert

fn main():
    w = Window.open("小乐器", width: 640, height: 360)
    defer:
        w.close()
    g = w.canvas()
    test = env_or("VELOPLAY_LESSON", "") == "1"
    var count = 0
    while w.next_frame() and not input.pressed(Key.Escape):
        if input.pressed(Key.Space) or test:
            sfx.coin()
            sfx.play_melody("C4 E4 G4 C5", bpm: 150, wave: Wave.Triangle)
            count = count + 1
        g.clear_color(0x102039FF)
        g.text(f"空格演奏   {count}", 210.0, 160.0, 26.0)
        w.present()
        if test:
            assert(count == 1)
            break
```

数字是音区，`bpm` 控制速度。把序列倒过来就能听到下降音阶。CI 上的断言检查触发次数，主机或浏览器静音时仍然可以通过。网页试玩需要先点击开始按钮启用声音。

## 第 5 步　让方砖成为真实地面

放置六块相连的砖，先用 `colliders` 在物理世界生成碰撞体，再在同一位置绘制地图。物理世界采用向下的重力，圆球触地后反弹。正常游玩时用固定步长模拟，画面更新和物理步进各自独立。

```velo
from std.game import Window, Vec2, Key, input, time
from std.game.physics import PhysicsWorld
from std.game.tilemap import TileMap
from std.os import env_or
from std.test import assert

fn main():
    w = Window.open("弹跳台", width: 640, height: 360)
    defer:
        w.close()
    g = w.canvas()
    world = PhysicsWorld.new(gravity: Vec2(0, 980))
    floor = TileMap.from_rows([[1, 1, 1, 1, 1, 1]], tile_size: 64.0)
    walls = floor.colliders(world, 128.0, 276.0)
    ball = world.dynamic_circle(300.0, 64.0, 16.0, restitution: 0.85)
    test = env_or("VELOPLAY_LESSON", "") == "1"
    while w.next_frame() and not input.pressed(Key.Escape):
        if test:
            for i in 0..50:
                world.step(1.0 / 60.0)
        else:
            while w.fixed_step():
                world.step(time.fixed_dt())
        p = ball.position()
        g.clear_color(0x102039FF)
        floor.draw(g, 128.0, 276.0, 0x33BAA2FF, gap: 2.0)
        g.circle(p.x, p.y, 16.0, 0xFFB22EFF)
        w.present()
        if test:
            assert(walls > 0 and p.y < 260.0 and ball.velocity().y < 0.0)
            break
```

注意绘图和生成碰撞体都使用偏移量 (128, 276)。只改一处就会让球撞上看不见的地板。球心完全落到地面时的高度是 276 − 16，即 260。测试在第 50 个物理步检查球心已回到这个高度上方，且竖直速度向上。

## 第 6 步　用按钮切换场景

点击「进入关卡」会把关卡压到场景栈顶，点击「回到首页」会弹出关卡。血条显示还剩 75% 的生命。按钮自行处理鼠标命中和点击状态。

```velo
from std.game import Window, SceneManager, input, Key
import std.game.ui as ui
from std.os import env_or
from std.test import assert

fn main():
    w = Window.open("场景栈", width: 640, height: 360)
    defer:
        w.close()
    g = w.canvas()
    scenes = SceneManager.new()
    scenes.push("首页")
    test = env_or("VELOPLAY_LESSON", "") == "1"
    while w.next_frame() and not input.pressed(Key.Escape):
        g.clear_color(0x102039FF)
        if scenes.current() == "首页":
            if ui.button("进入关卡", 220, 150, 200, 52) or test:
                scenes.push("关卡")
        else:
            ui.health_bar(180, 80, 280, 18, 75, 100, 0x59D6A8FF)
            if ui.button("回到首页", 220, 150, 200, 52):
                scenes.pop()
        w.present()
        if test:
            assert(scenes.current() == "关卡" and scenes.depth() == 2)
            scenes.pop()
            assert(scenes.current() == "首页")
            break
```

在循环外创建场景管理器，避免每帧重置场景。`current()` 给出当前名称，你决定绘制哪些内容。若要实现暂停菜单，可以沿用压栈与弹栈的做法，只在关卡处于栈顶时推进物理模拟。

## 第 7 步　进入三维世界

`Camera3D.new` 的两个位置依次是观察点和目标点。按住右键环视，用 WASD 移动。先提交地面和旋转方块，再用二维画布叠加准星。地面和方块一共是两个三维实例。

```velo
from std.game import Window, input, Key, time
from std.game.d3 import Camera3D, Mesh, Vec3, Quat, sun, sky, instances
from std.os import env_or
from std.test import assert

fn main():
    w = Window.open("浮岛", width: 640, height: 360)
    defer:
        w.close()
    g = w.canvas()
    eye = Camera3D.new(Vec3(3, 3, 5), Vec3(0, 1, 0))
    sun(Vec3(-1, -1, -0.5), power: 2.0)
    sky(0x19459AFF, 0xFFE0B8FF)
    test = env_or("VELOPLAY_LESSON", "") == "1"
    while w.next_frame() and not input.pressed(Key.Escape):
        eye.fps_controller()
        eye.begin()
        Mesh.plane().draw(Vec3(0, 0, 0), 0x253A58FF, scale: Vec3(12, 1, 12), grid: 1.0)
        spin = Quat.euler(time.elapsed(), 0.3, 0.0)
        Mesh.cube().draw(Vec3(0, 1, 0), 0xFF9E39FF, spin)
        g.circle(320.0, 180.0, 2.0, 0xFFFFFFFF)
        assert(instances() == 2)
        w.present()
        if test:
            break
```

尝试把相机移得更近，观察方块透视变化。准星仍留在屏幕中心。在展厅的《琥珀空庭》中，雷达也使用这套二维画布，玩家位置来自三维世界的 X、Z 坐标。

## 第 8 步　发布自己的小游戏

下面把鼠标输入、碰撞判定、分数和音效拼成「点亮星星」。点击黄色星星后，它会跳到另一边。用距离平方和半径平方比较，省去一次开方。`@cfg` 让浏览器构建跳过读取操作系统环境变量的测试入口。

```velo
from std.game import Window, input, Key, Mouse
from std.game.audio import sfx
from std.test import assert
from std.os import env_or

@cfg(arch = "wasm32")
fn testing() -> Bool:
    return false

@cfg(not(arch = "wasm32"))
fn testing() -> Bool:
    return env_or("VELOPLAY_LESSON", "") == "1"

fn main():
    w = Window.open("点亮星星", width: 640, height: 360, fps: 60)
    defer:
        w.close()
    g = w.canvas()
    var x = 120.0
    var score = 0
    while w.next_frame() and not input.pressed(Key.Escape):
        p = input.mouse_pos()
        dx, dy = p.x - x, p.y - 180.0
        hit = input.mouse_pressed(Mouse.Left) and dx * dx + dy * dy <= 900.0
        if hit or testing():
            score = score + 1
            x = 640.0 - x
            sfx.coin()
        g.clear_color(0x102039FF)
        g.circle(x, 180.0, 30.0, 0xFFBF43FF)
        g.text(f"点击星星   {score}", 220.0, 46.0, 24.0)
        w.present()
        if testing():
            assert(score == 1 and x == 520.0)
            break
```

**用 Studio 发布**　新建 2D 游戏，把本节代码保存到 `src/main.vl`。F11 试玩，确认点击得分。点工具栏「打包 .exe」或「导出网页版」。项目图标来自根目录的 `app.ico`，素材放在 `assets/`。本节不需要外部素材。

**用命令行发布**　把本节保存为独立的 `main.vl`，从所在目录执行以下命令。命令行需要能找到包含 VeloPlay 工具链的 `velo`。使用 Studio 的按钮不需要配置 PATH。

```powershell
velo check main.vl
velo build main.vl -o Stars.exe
velo run main.vl
velo bundle main.vl -o dist/Stars.exe
velo bundle main.vl --web -o dist/web
```

第三条命令运行游戏，按 Esc 退出后继续。桌面版只分享 `dist/Stars.exe`。网页版把 `dist/web/` 整个目录上传到 Netlify，或把里面的文件压缩到 ZIP 根目录交给 itch.io。保留 `index.html`、`game.wasm`、`assets.vpak`、`velo_play.js`、`velo_play_bg.wasm`，通过 HTTPS 或本机 HTTP 服务访问。直接双击 HTML 会被浏览器本地文件策略拦截。

**继续练习**　去 [游戏展厅](/play/) 下载完整源码。给《青苔哨塔》修改塔的射程，给《柚子弹弓》修改发射角，或给《琥珀空庭》换一组日晶位置。在 Studio 中可从「打开官方示例」找到这三份单文件程序。`std.game.best_score` 按游戏键保存最高成绩，Windows 默认写入用户本地应用数据目录下的 `VeloPlay/scores/`，网页使用当前站点的本地存储。存储被禁用时仅保留当局记录。

在仓库根目录用 `node tools/verify_game_dev.mjs --showcase` 复验本教程和三款游戏。验证器从 Markdown 逐段提取完整程序，运行 `velo check`、`velo build`、`velo run`，并为第 8 步与展厅游戏分别打包桌面和网页版本。
