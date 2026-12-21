# Velo Defender V · 长夜守望

从风铃草原到熔火峡谷，再到极光冰原，守住沿途的三座灯塔。三关依次有 5、6、7 波敌人，每关最后一波都有首领。只要灯塔还有生命，就能继续布防。

Windows 玩家直接打开 `VeloDefender.exe`。网页版点击“开始游戏”，再选“开始战役”和第一张地图。拿到源码后，用 Velo 5.0 在含 `velo.toml` 的工程目录执行 `velo run .`。下文命令均以该目录为起点。

## 守住第一关

开局有 225 资金。先在弯道内侧建一座游侠塔和一座火炮塔，剩下 65。击败前两只敌人后，就够在火炮射程内补一座寒霜塔。寒霜让敌人聚在弯道上，火炮一发就能击中多个目标。

| 操作 | 用法 |
| --- | --- |
| 点击塔牌或按 `1`、`2`、`3` | 依次选择游侠、火炮、寒霜，再点地图上的“+”建造 |
| 点击已建的塔 | 选择升级路线，或拆除并返还累计投入的 70%，向下取整 |
| 空格 | 波间迎战，交战中暂停，暂停时继续 |
| `Q` 或“天火” | 交战中选中技能，再点地面，造成范围伤害并减速 |
| `F` / `Esc` | 切换一倍与两倍速 / 取消当前选择，无选择时暂停 |
| 主菜单 `L` | 切换中英文。游戏设置中还可调音量和屏幕震动 |

游侠塔可选远射或速射，火炮塔可选重炮或扩大爆炸范围，寒霜塔可选强化减速或提高伤害。选定路线后还能再升一级。每波结束会重置天火冷却，普通波次可以放心用。首领生命低于一半会狂暴加速，最后一波建议留一次天火拦截。

**局内资金**来自击杀和守完一波的奖励。**王国金币**来自通关，回到选关页可用 40 金币升一级补给，每级为所有关卡增加 15 初始资金，最多三级。

## 存档

`std.save.SaveFile` 在 `defender5` 槽位保存已解锁关卡、金币、补给、前三名成绩和设置。离开未结算的战斗后，需要从该关开头重玩。

- Windows 发布版默认使用 `%LOCALAPPDATA%\Velo\VeloDefender\saves\slot-defender5.sav`。开发时可将 `VELO_SAVE_DIR` 设为绝对目录，单独保存调试进度。
- 网页版存入浏览器的 `localStorage`，按站点和游戏目录隔离。清除站点数据会清除进度。
- 主存档缺失或校验失败时，运行时会尝试上一份有效备份。若画面提示存档不可用，本次进度仅保留在内存中。

## 修改游戏

入口是 [src/main.vl](src/main.vl)。窗口使用 1280 × 720 的逻辑坐标。`std.game` 负责输入、画布、精灵图集和镜头震动，`std.game.audio` 合成旋律与音效。追踪弹和粒子使用 `@soa` 存储。

| 数据文件 | 修改要点 |
| --- | --- |
| [levels.csv](assets/levels.csv)、[waves.csv](assets/waves.csv) | `std.csv.read_as` 将表格读入结构体。每关的 `first` 是从 0 开始的波次索引，`waves` 是连续波数 |
| [roads.csv](assets/roads.csv)、[pads.csv](assets/pads.csv) | 道路位于 16 × 8 网格中。`std.game.tilemap.Grid` 用 A* 找出从左到右的路线，编辑时保持起终点连通，塔位另表配置 |
| [foes.csv](assets/foes.csv)、[towers.csv](assets/towers.csv) | 调整敌人属性、塔价、射程和冷却。每种塔占连续五行，依次为基础塔、两个分支、两个对应终阶。`std.ai.FSM` 管理敌人的追击、冲刺、狂暴与攻击 |
| [locales/](assets/locales/) | `std.game.i18n` 读取中英文 CSV。新增文案时在两张表中使用同一个键 |

### 重建图集与发布

工程已附带可运行的素材。修改原画后，在仓库版工程中执行 `velo run tools/atlas.vl`。[图集工具](tools/atlas.vl) 用 `std.img` 裁切 `tools/units.png`，处理透明边缘，生成 4 列 × 2 行的 `assets/units.png`，每帧 160 × 160。它还会重建 `app.ico`、`assets/crest.png`，并将 `tools/lands.png` 上下拆成峡谷和冰原背景。

```powershell
velo bundle . --preset desktop --icon app.ico
velo bundle . --preset itch-web
```

Windows 桌面版输出到 `dist/desktop/VeloDefender.exe`，已内嵌 `assets/`。网页预设需要包含 Web 运行时的工具链。把 `dist/VeloDefender.zip` 整包上传到 itch.io 的 HTML5 项目，或解压后通过 HTTP 服务打开根目录的 `index.html`。
