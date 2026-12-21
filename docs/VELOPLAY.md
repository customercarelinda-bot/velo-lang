# VeloPlay 游戏开发

[游戏打包与验收](GAME_BUNDLE.md)介绍单文件 EXE、浏览器 WebGPU/WebGL2、Web Audio 和 Studio 游戏模板。

VeloPlay 随仓库中的原生编译器和运行时一起构建。早期的 Velo v3.0 安装和 Studio 4.0.0 的首个安装包未包含此模块。下面的 PowerShell 命令从仓库根目录运行，使用刚编译的工具链。

```powershell
cargo build --release --locked -p velo-cli -p velo-rt
.\target\release\velo.exe run examples/games/01_window_input.vl
```

[窗口示例](../examples/games/01_window_input.vl)中，按住 WASD 或推动左摇杆改变红、绿通道，点击鼠标左键、按空格或手柄南键切换蓝色背景。标题显示实际 FPS 和连接的手柄数。按 Esc 或关闭窗口退出。原生窗口需要桌面和可用的图形适配器。Windows 使用系统窗口和手柄 API。Linux 构建依赖 gilrs 要求的系统设备接口 libudev 及其开发文件，窗口使用 X11 或 XWayland。网页导出使用 winit 的浏览器事件循环和 HTML 画布，支持键鼠与触摸。手柄和多窗口联机请使用桌面版。

## 选择入口

- **自动主循环**使用文件级 `@game`，可以只写需要的回调。每个文件只放一份入口，不能再写显式 `main`。可选设置按名称填写，标题默认 VeloPlay，虚拟分辨率默认 800 × 600，默认允许调整大小、开启垂直同步。帧率上限 `fps` 默认为 0，表示没有额外软件限速，实际呈现仍可能受显示器、垂直同步或驱动限制。
- **显式循环**参见[可自动退出的窗口程序](../crates/velo-cli/tests/fixtures/game_explicit.vl)。用 `Window.open` 打开，`next_frame` 读取输入，`poll_event` 与 `event` 依次取得事件，`fixed_step` 消耗固定步，`canvas` 取得绘制接口，`present` 提交这一帧，最后关闭窗口。可以在同一线程关闭后重开。窗口、画布与场景管理器引用当前活动窗口，不能同时打开多个独立窗口。
- **显示设备验收**还可以直接运行[五种回调样例](../crates/velo-cli/tests/fixtures/game_hooks.vl)。它会检查时间缩放、固定步、插值和场景切换，输出 `hooks ok` 后自行退出。显式窗口样例连续开关两次，成功时输出 `explicit ok`。

宽高参数固定游戏坐标系。例如，1280 × 720 的游戏在 1920 × 1200 的客户区中会居中显示为 1920 × 1080，上下各留 60 像素的黑边。窗口缩放、显示器 DPI 改变及全屏切换都沿用这一规则。`Window` 与 `Canvas` 的宽高仍为 1280 × 720。原生版按 F11 进出无边框全屏，网页版可用页面上的全屏按钮。

## 一帧发生了什么

[游戏标准库](../stdlib/game/)按模块声明原生接口。[主模块](../stdlib/game/mod.vl)负责窗口和每帧的调度。编译器把入口展开成普通调用和退出清理。窗口创建完成后调用一次 `init()`，随后按下表执行。

| 顺序 | 回调 | 用途 |
| --- | --- | --- |
| 1 | `on_event(e: Event)` | 每件事件一次。读取 `kind`、`code`、`id`、`x`、`y`，用 `EventKind` 判断种类。 |
| 2 | `fixed_update(dt: f32)` | 每帧零到多次，固定每步 1/60 秒。按下边沿宜在事件或每帧更新里处理，避免重复消费。 |
| 3 | `update(dt: f32)` | 每渲染帧一次，适合读输入和更新状态。 |
| 4 | `draw(g: Canvas)` | 通过 `clear` 提交 0 到 1 的线性 RGB 清屏色，`set_title` 更新窗口标题。返回后由主循环呈现。 |

回调形参可以省略类型。Velo 主机端浮点运算沿用 Float 单字 ABI。时钟按纳秒计时，`time.dt()` 与 `time.elapsed()` 是缩放后的秒数。每帧最多计入 250 毫秒真实时间，避免窗口被拖动或进程挂起后积压大量物理更新。`time.fps()` 每隔至少 250 毫秒重新计算，使用真实时间。可读写的 `time.scale` 在 0 到 16 之间，0 暂停模拟，按键、绘制和真实帧率统计继续运行。`time.alpha()` 是不足一个固定步的比例，用于在前后两次物理状态之间插值。

## 场景与输入

`SceneManager.new()` 重置当前窗口的场景栈。`std.game.scenes()` 或窗口的 `scenes()` 取得原栈。用 `push` 叠加暂停页，`pop` 返回，`switch` 替换栈顶。每个场景由字符串标识，按 `current()` 的结果选择更新和绘制逻辑。可选的 `fade` 是一次完整过渡的模拟秒数，过半时在黑屏处切换，连续请求按先后执行。可通过 `transitioning()` 防止重复触发。

| 设备 | 常用接口及约定 |
| --- | --- |
| 键盘 | `input.down`、`pressed`、`released` 分别表示持续、按下、松开。物理键码可用 `Key.W`、`Key.Space` 等。`wasd()` 与 `arrows()` 对斜向做归一化，右、下为正。 |
| 鼠标 | `mouse_pos()` 与未锁定时的 `mouse_delta()` 使用虚拟画布坐标。锁定时读取设备原始相对运动。`mouse_wheel()` 为竖直滚动行数。`mouse_world(cam)` 通过相机中心、缩放和旋转弧度还原世界坐标。`mouse_down`、`mouse_pressed`、`mouse_released` 接受 `Mouse.Left` 等按钮。`hide_mouse` 和 `lock_mouse` 默认开启，传 false 恢复，锁定返回是否成功。 |
| 手柄 | `pad_count()` 和 `pad_id(index)` 枚举已连接设备，断开后 ID 可能不连续。`stick(id, right)` 默认读取最活跃的左摇杆。径向死区默认 0.15，可用 `deadzone` 调节。`pad_down`、`pad_pressed`、`pad_released` 先传按键再传可选 ID。`rumble(id, strong, weak, ms)` 接受 0 到 1 的两路强度，设备不支持时返回 false。 |
| 动作 | `input.bind` 可把键盘、鼠标和手柄按钮映射为同一个动作。`action_pressed` 在第一个绑定按下时触发，`action_released` 在最后一个绑定松开时触发，`action_down` 表示至少一个仍然按住。 |

按键短按可以在同一帧同时产生按下与松开。失焦时清除按住状态，解除光标捕获并暂停音频。重新聚焦后从原位置继续播放，手动暂停的声音仍保持暂停。点击黑边不会触发画布按下事件，拖出画布时松开仍然生效。手柄不可用时键鼠仍能工作。

### 记录并回放原生窗口的输入

在同一份程序和资产上重现问题。下列命令在仓库根目录执行，第一次运行时按键或移动鼠标，按 Esc 退出。每次打开窗口会覆盖指定的录制文件，单个文件对应一次窗口会话。

```powershell
$env:VELOPLAY_RECORD = Join-Path $PWD 'target\repro.vpi'
.\target\release\velo.exe run examples/games/01_window_input.vl
$env:VELOPLAY_REPLAY = $env:VELOPLAY_RECORD
Remove-Item Env:VELOPLAY_RECORD
.\target\release\velo.exe run examples/games/01_window_input.vl
Remove-Item Env:VELOPLAY_REPLAY
```

回放读取每帧的纳秒间隔、焦点、按键边沿、动作绑定、指针、手柄状态和原始回调顺序。录制会保留按键内容，分享前请检查。回放和录制不能同时启用。虚拟分辨率不匹配、文件头损坏或帧数据不完整会触发诊断。读完最后一帧后 `next_frame` 返回 false。测试机可在回放前设置 `$env:VELOPLAY_HEADLESS='1'`，省略窗口和帧间等待，结束后用 `Remove-Item Env:VELOPLAY_HEADLESS` 恢复。游戏自行读取的随机源、系统时钟、网络消息、存档及外部文件不在录制范围内，复测时需保持一致。

## GPU 画布与相机

[星潮巡航](../examples/games/02_sprites_camera_shader.vl)用离屏画布绘制四帧飞船，并逐帧更新 50,000 个精灵的位置。空格触发震动与闪白，Tab 切换后处理，按住 W 加快尾焰动画。要复测，先在 PowerShell 中设置 `$env:VELOPLAY_BENCH='1'`，再运行该示例。程序预热 60 帧后统计 300 帧，随后退出。用 `Remove-Item Env:VELOPLAY_BENCH` 恢复交互模式。

- **合批**按提交顺序进行。连续精灵共用目标、纹理、滤镜、混合模式和着色器时进入同一次绘制。颜色、位置和翻转可以各不相同。清屏与切换目标会拆批。`draw_calls()` 统计当前帧已排入的绘制批次和显式后处理，清屏操作不计入。星群的一批只覆盖星群本身。
- **精灵与图元**可查阅 [Canvas 接口](../stdlib/game/mod.vl)与[标准库测试](../examples/stdlib_tests/game.vl)。位置和尺寸使用虚拟画布像素，角度为顺时针弧度。几何图元的归一化锚点指定旋转和缩放中心。精灵的锚点落在传入的位置。颜色是打包的 sRGB `0xRRGGBBAA`。PNG 纹理按规范化路径缓存，取样可选最近邻或双线性。
- **字体**使用内置[得意黑及其许可](../crates/velo-game/assets/fonts/README.md)。分发包含字体的游戏时请附带 [OFL.txt](../crates/velo-game/assets/fonts/OFL.txt)。支持 TTF、OTF 轮廓和按字形横排，缺字时回退到内置字体。未提供复杂文字整形或彩色表情。
- **自定义滤镜**见星潮示例里的 `planet_shader`。传给 `Shader.wgsl` 的函数接收纹理坐标、线性颜色、模拟时间和强度，返回直通 alpha 的颜色。示例采用 WGSL 路径，代码经 Naga 验证后按窗口缓存。切回屏幕坐标绘制界面前先重置相机。

## 声音实验室

在桌面上运行 `.\target\release\velo.exe run examples/games/03_audio_synth.vl`。[演示程序](../examples/games/03_audio_synth.vl)只用合成器生成声音，无需额外文件。

| 操作 | 效果 |
| --- | --- |
| 主键盘 1 到 8 | 跳跃、金币、激光、爆炸、受击、升级、点击、游戏结束 |
| 9 | 带包络的方波从 440 Hz 滑到 880 Hz |
| 按住鼠标左键拖动 | 让声源绕中央监听点移动。左右位置改变声像，拉远降低音量 |
| 空格 | 在三角波伴奏、正弦波伴奏、关闭之间切换，过渡 0.28 秒 |
| M / Esc | 切换静音 / 退出 |

### 选用声音来源

`@game` 自动提供常用类型与音频命名空间。[最小入口](../crates/velo-cli/tests/fixtures/game_synth.vl)展示了合成、滑音和旋律。[标准库音频示例](../examples/stdlib_tests/game.audio.vl)可在没有窗口的情况下运行，包含显式导入、八种预设与三条总线。完整签名在 [std.game.audio](../stdlib/game/audio.vl)。

| 需求 | 使用方法 |
| --- | --- |
| 预加载短音效 | `Sound.load` 解码到内存。同一文件复用 PCM，每次播放返回独立的 `Voice`。音高倍率也会改变播放速度。游戏中可用 `rand(0.9, 1.1)` 给每次触发加一点变化。 |
| 循环长音乐 | `Music.stream` 探测文件，播放时启动后台解码。默认全曲循环。播放前设置 `loop_points`，开头播放一次，随后在原音轨秒数区间 `[start, end)` 重复。循环点取整到音频帧，选择波形相接的位置可避免接缝爆音。 |
| 更换音乐 | `fade_in`、`fade_out`、`crossfade` 都以秒为单位。交叉淡化从新曲目预缓冲完成后开始，两个音量按样本线性过渡。参见[文件播放测试](../crates/velo-cli/tests/fixtures/game_audio.vl)，测试所需的两个 WAV 由 [Rust 测试](../crates/velo-cli/tests/stage35.rs)生成。 |
| 编写音效 | `Synth` 支持正弦波、方波、锯齿波、三角波、白噪声和粉红噪声。频率单位为 Hz，时长包含释放段。`env` 设置起音与释放，`adsr` 依次设置起音秒数、衰减秒数、保持电平、释放秒数。`lowpass` 设置低通截止频率。 |
| 编写旋律 | `sfx.play_melody` 用空格隔开音符，支持 C4、F#4、Bb4 或简谱 1 到 7。1 对应 C4，撇号升八度，逗号降八度。R 或 0 表示休止。默认一拍，后缀 `:0.5` 表示半拍，`:2` 表示两拍。 |

### 混音、定位与设备

主音量、音乐和音效总线的范围为 0 到 1。旋律和流式音乐走音乐总线，预设、短音效和自定义单音走音效总线。静音期间播放位置继续推进。暂停某一声部请用它的 `pause` 和 `resume`。当前最多有 128 个活跃声部，超限时优先回收最早的音效。最终输出峰值限制在 1，叠加大量声音时应留出余量。

`audio.listener` 设置监听位置、半音量距离和朝右的单位方向。`play_at` 设定声源位置，`Voice.position` 可在播放中移动它。省略 z 等价于二维平面。三维距离决定衰减，朝右向量上的投影决定等功率立体声声像，不提供 HRTF 或环境反射。

目前原生设备输出使用 CPAL，Linux 主机还需要系统 ALSA 开发文件。设备以默认格式运行，驱动支持时优先请求 256 帧缓冲。文件解码使用 Symphonia，支持 PCM WAV、Ogg Vorbis、MP3 和 FLAC。每路流缓冲 16,384 个立体声帧，短循环最多另缓存 8,192 帧，内存不随曲长持续增加。首次播放会等待最多 2,048 帧数据或文件结束。音频引擎在首次使用时创建。关闭窗口或调用 `audio.close` 会释放本次会话中的音频资源，旧句柄应随之丢弃。浏览器版通过 Web Audio 播放 Rust 解码或合成的音频，玩家点击开始后启用声音。

打开默认设备失败时会启用静音输出，`audio.available()` 返回假，`audio.error()` 给出原因。静音输出仍按时钟计算真实的混音样本，`audio.peak()` 可用于观察最近一块的信号。无声卡 CI 可运行下面的测试，无需显示器或额外素材。

```powershell
cargo test --locked -p velo-game audio::
cargo test --locked -p velo-cli --test stage35
```

## 星港调度

[星港调度源码](../examples/games/04_physics_ui_tilemap.vl)在离屏画布上绘制钢板，再把它作为瓦片贴图。关卡、路线、音效和 UI 都不需要另行下载素材。

```powershell
.\target\release\velo.exe run examples/games/04_physics_ui_tilemap.vl
.\target\release\velo.exe build -O3 examples/games/04_physics_ui_tilemap.vl -o target/OrbitalDispatch.exe
.\target\OrbitalDispatch.exe
```

按空格或点「开始游戏」切换运行和暂停。点击可达的空地，青色航线从左下角的信标重新规划到新终点。右侧摇杆控制橙色货箱，R 键恢复耐久并重新投放。勾选「碰撞线框」可以查看合并后的墙体，Esc 退出。青色信标沿网格路径运动，橙色货箱由独立的刚体模拟驱动，两者共用同一份地图。

### 碰撞和物理

[碰撞与物理的可运行测试](../examples/stdlib_tests/game.physics.vl)展示了两种用法。坐标以像素为单位，向右、向下为正，时间用秒，角度用弧度。

- 仅需判断碰撞时，在 [std.game.physics](../stdlib/game/physics.vl) 中用 `Rect`、`Circle` 或 `Polygon` 构造 `Shape`。矩形取左上角与宽高，圆取圆心与半径，多边形按轮廓顺序传入交替的 x、y 坐标。边缘接触算命中。`overlap` 返回应施加给调用者的分离位移，未穿透时为零。简单凹多边形的位移能分离形状，但可能比最短位移长。
- 大量形状可使用 `SpatialGrid`。按 ID 插入，移动后用相同 ID 更新。`query` 会做精确相交测试并去重。对单个形状、网格或物理世界用 `raycast` 获取命中标志、点、法线、距离和 ID，方向向量不能为零。
- 需要力学响应时，先打开窗口，再创建 `PhysicsWorld`。动态、静态和运动学刚体支持矩形与圆形，刚体位置取中心。创建时可设 `restitution` 和 `friction`。铰链使用世界坐标支点，弹簧可调原长、刚度和阻尼。
- 每次固定步调用 `step` 后立即检查 `on_trigger_enter`，或用 `dispatch_triggers` 遍历本步新进入的传感器与刚体 ID 对。下一步会清空上一批事件。用 `debug_draw` 在当前画布上叠加线框。

### 地图与寻路

[地图与寻路测试](../examples/stdlib_tests/game.tilemap.vl)包含二维数组叠层、TMJ 与 TMX 文件加载、碰撞、带权地形和离屏绘制。

- [std.game.tilemap](../stdlib/game/tilemap.vl) 提供 `TileMap.from_rows` 和 `add_layer`。0 表示空格，非零值是瓦片 ID。可选用 `set_tileset` 指定图集。绘制时按相机视口筛选格子，返回实际提交的瓦片数量。
- `TileMap.load` 支持 JSON、Tiled 正交 TMJ 和 TMX，包括图层组、分块、外部 TSJ/TSX 图集，以及 CSV、XML、Base64 和 gzip/zlib 压缩的图层数据。当前每个瓦片集使用一张图集，暂不支持等距地图、逐瓦片独立图片或 Zstandard。
- `colliders` 会合并选中图层的实心格并创建静态刚体。只需在建关时执行一次，原点与绘制时保持一致。默认选择非零格，也可指定实心瓦片 ID。
- `grid` 创建寻路快照。直接用 `Grid.from_costs` 时，0 表示阻塞，正数表示进入该格的代价。`terrain_grid` 接收自定义地形和权重函数。四方向 A* 的端点使用格坐标，结果含首尾，不可达时返回空列表。
- 多个单位前往同一目标时，用 `flow` 做一次反向最短路计算。后续方向和剩余代价查询均为常数时间，不可达时距离为 −1。修改代价后需重建流场。修改地图不会自动更新已生成的刚体或网格。

### 粒子与补间

[粒子测试](../examples/stdlib_tests/game.fx.vl)覆盖 [std.game.fx](../stdlib/game/fx.vl) 中的 31 条补间曲线、持续发射、单次爆发和拖尾。窗口在每帧开始时根据模拟时间推进粒子。每帧调用一次 `fx.draw`，无窗口测试才需手动 `fx.update`。

`ParticleEmitter` 可设速率、方向、散射角、速度、重力、首尾颜色与尺寸、缩放曲线和寿命。颜色格式为 RRGGBBAA。不同移动物体的 `trail` 应指定不同的 `channel`，避免连线。每个会话最多容纳 65,536 个存活粒子，满载时丢弃新粒子。`Tween.value` 直接按进度插值，`Tween.new` 则支持按时间取样。

### 即时界面

[控件测试](../examples/stdlib_tests/game.ui.vl)演示 [std.game.ui](../stdlib/game/ui.vl) 的调用参数。每帧重画控件，滑块和复选框的返回值要写回游戏状态。控件按画布像素定位，绘制后恢复世界相机。默认使用控件类型和坐标识别状态，移动中的控件应传入稳定的非零 `id`。

按钮在内部按下并在内部松开才触发，可关闭点击音效。血条会延迟收回白色损伤条。点击对话框可立即显示剩余文字。虚拟摇杆取圆心和半径，返回经过死区处理的方向向量。当前支持鼠标左键或一个主触点。暂停模拟时菜单仍可交互。

窗口关闭会清理会话资源。长时间运行或频繁切关时，可主动关闭物理世界与空间网格，释放地图、寻路网格与流场，移除不再使用的发射器。

## 光塔与轻量 3D

[光塔](../examples/games/05_simple_3d.vl) 在 30 行内创建一片带网格的地面、底座、旋转立方体和球体。用 WASD 漫游，Q 下降、E 上升，按住右键环视，Esc 退出。

```powershell
.\target\release\velo.exe run examples/games/05_simple_3d.vl
.\target\release\velo.exe build -O3 examples/games/05_simple_3d.vl -o target/LightTower.exe
```

结合 [std.game.d3](../stdlib/game/d3.vl) 和[数学与模型测试](../examples/stdlib_tests/game.d3.vl)学习场景搭建。

1. 打开窗口后创建 `Camera3D`。坐标系为右手系，Y 轴向上。视场角用度，四元数旋转用弧度。`Mat4` 按列存储，`transform_point` 包含齐次除法。
2. 每帧先更新相机，再调用相机的 `begin`。第一人称控制器也支持锁定鼠标。轨道控制器使用鼠标左键拖动和滚轮缩放。相机和资源句柄在窗口内复用。
3. 用 `Mesh` 构造立方体、球、水平面或圆柱。在绘制时指定位置、旋转、缩放、颜色。单位球和圆柱的半径是 0.5。水平面的 `grid` 参数指定世界坐标下的网格间距。
4. 太阳光、环境光、雾和天空设置会保留。每帧可提交最多 8 盏有作用半径的点光源。方向光使用一张 1024×1024 近场阴影贴图。天空可选程序渐变或等距柱状投影全景图。
5. 同一窗口直接用 2D Canvas 绘制准星、血条和菜单。3D 通道使用深度测试及背面剔除，HUD 最后叠加。仅使用 2D 时不创建 3D 渲染管线。

### 外部资源

`Model.load` 可加载静态 GLB、glTF 和 OBJ/MTL，支持节点变换、基础颜色、UV 以及 PNG/JPEG 贴图。外部资源需位于模型所在目录或其子目录。相同规范路径共用缓存。单材质网格可用 `textured` 替换漫反射贴图。当前支持透明镂空，暂未支持半透明排序、骨骼和形态动画、Draco 压缩或完整 PBR 材质。

## 双星信标与多人联机

[双星信标](../examples/games/06_multiplayer_echo.vl) 使用两个独立进程。主进程在本机回环地址选择空闲端口，启动服务器和第一位玩家。它再用相同的程序与参数启动第二位玩家。只需执行一次命令。点击任一窗口，用 WASD 或方向键移动角色，观察另一个窗口中的队友、UDP 帧数和 RTT。按 Esc 退出。

```powershell
.\target\release\velo.exe run examples/games/06_multiplayer_echo.vl
.\target\release\velo.exe build -O3 examples/games/06_multiplayer_echo.vl -o target/TwinBeacons.exe
```

### 连接与消息

可运行的[连接与房间测试](../examples/stdlib_tests/game.net.vl)展示了 [std.game.net](../stdlib/game/net.vl) 的完整调用顺序。[嵌套消息测试](../crates/velo-cli/tests/fixtures/game_codec.vl)演示了包含中文字符串、三维位置和枚举分支的消息。

- `NetServer.listen` 默认绑定回环地址，端口 0 自动分配同一端口号的 TCP 和 UDP 套接字。用 `port` 取得端口。`NetClient.connect` 初始连接可能短暂阻塞。用 `valid` 和 `last_error` 检查初始化结果。
- 每帧为服务器和客户端调用 `poll`，暂停模拟时也要继续。它驱动握手、收发、心跳和超时检测，返回待收消息数。`connected` 表示 TCP 握手完成，`udp_ready` 表示可发送快照。`ping_ms` 首次应答前返回 −1，数值包含应用轮询等待时间。
- 关键操作走默认 TCP 通道，频繁更新的位置快照可指定 UDP。`send` 直接接受数据结构体或枚举。用 `recv` 获取 `Packet`，检查 `ok` 后用 `read[T]` 或 `decode[T]` 取得 `Result`。发送函数返回布尔值，调用方应处理发送失败。
- 编译器支持整数、浮点数、布尔值、字符、字符串，以及它们组成的嵌套数据结构体和枚举。字段名、顺序和类型参与消息结构校验。资源句柄、借用、类、容器和自定义析构对象不能直接作为消息字段。结构不匹配或数据损坏时应处理 `Err`。
- 用 `join` 切换房间，`peers` 查看人数，`broadcast` 按房间广播，`disconnected` 逐个读取离线玩家 ID。服务器应先核对玩家身份与坐标等业务约束，再转发快照。接收方按帧号丢弃过时状态，逐个坐标调用 `lerp_state` 平滑移动。
- 编码后单条 TCP 消息最多 1 MiB，UDP 最多 1,152 字节。收件箱最多 1,024 条或 4 MiB。网络端点的生命周期独立于窗口，应在创建它们的线程上轮询和关闭。

### 局域网与互联网

跨设备时，服务端监听可达的本机地址，客户端连接实际主机与端口。两个协议都要能到达服务端。示例只使用回环地址，没有更改本机防火墙。当前传输为明文，未内置 TLS、账户身份认证、自动 NAT 穿透或中继。请先在可信网络内测试，公网部署需另行提供访问控制和传输保护。

### 桌面自动验收

以下命令从仓库根目录运行，使用上面生成的两个原生程序。3D 演示持续提交四个网格，双窗口演示要求双方各自收到对方至少 45 次位置变化，并取得双方的 TCP 确认消息。

```powershell
$env:VELOPLAY_3D_TEST = '1'
$env:VELOPLAY_NETWORK_TEST = '1'
try {
    .\target\release\velo.exe run examples/games/05_simple_3d.vl
    if ($LASTEXITCODE) { throw '3D JIT failed' }
    .\target\LightTower.exe
    if ($LASTEXITCODE) { throw '3D AOT failed' }
    .\target\release\velo.exe run examples/games/06_multiplayer_echo.vl
    if ($LASTEXITCODE) { throw 'Network JIT failed' }
    .\target\TwinBeacons.exe
    if ($LASTEXITCODE) { throw 'Network AOT failed' }
} finally {
    Remove-Item Env:VELOPLAY_3D_TEST, Env:VELOPLAY_NETWORK_TEST
}
```

## 验收命令

```powershell
cargo test --workspace --locked
cargo test --locked -p velo-cli --test stage36
cargo test --locked -p velo-cli --test stage37
.\target\release\velo.exe doc std -o target/phase37-doc
.\target\release\velo.exe run crates/velo-cli/tests/fixtures/game_hooks.vl
.\target\release\velo.exe run crates/velo-cli/tests/fixtures/game_explicit.vl
.\target\release\velo.exe build examples/games/01_window_input.vl -O3 -o target/velo-play.exe
```

工作区测试可以在没有显示器的环境检查输入事件、编译结果和 ABI。带窗口的程序应在可交互桌面运行。手柄事件回放可覆盖拔插、按键合并和死区，确认震动强度仍需要支持力反馈的实体设备。

在 Windows 桌面可运行下面的自动验收。它会启动游戏，切换目标，检查改道、反弹和粒子数量，并在第 165 帧退出。计数随实际帧间隔变化。

```powershell
$env:VELOPLAY_GAMEPLAY_TEST = '1'
try {
    .\target\release\velo.exe run examples/games/04_physics_ui_tilemap.vl
    if ($LASTEXITCODE) { throw 'JIT gameplay test failed' }
    .\target\OrbitalDispatch.exe
    if ($LASTEXITCODE) { throw 'Native gameplay test failed' }
} finally {
    Remove-Item Env:VELOPLAY_GAMEPLAY_TEST
}
```
