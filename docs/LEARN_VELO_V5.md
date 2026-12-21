# 跟着一场夜跑学 Velo 5.0

你负责一场名叫“星港夜跑”的比赛。计时器有时会多记一圈，报名表里的编号带前导零，赛后还要给选手发一张成绩卡。这些小事正好用来学习编程。最后一课会把名单、冠军卡和 PDF 成绩单打成一份可以直接打开检查的 ZIP。

| 想先做什么 | 从这里开始 | 完成后自查 |
| --- | --- | --- |
| 第一次写程序 | [一、起跑](#start) → [二、整理记录](#records) | 能独立算出总圈数和总用时 |
| 准备算法比赛 | [三、算法速通](#algo) | 会把题面的编号、区间和输入格式翻译成代码 |
| 做日常工具 | [四、表格和矩阵](#tables) → [五、修图和图集](#images) | 能处理缺项，检查表格、像素和图集索引 |
| 让程序保存数据、接收请求 | [六、数据与网络](#services) | 能区分回滚事务、恢复旧档、请求失败和 HTTP 错误状态 |
| 做游戏或模拟 | [七、角色和决策](#ai) | 能解释每步为何选择这个动作 |
| 交付完整成果 | [八、打包成绩单](#finish) → [九、Studio 工作流](#studio) | 解压比赛资料，在编辑器中复测和调试 |

本教程面向 Velo **5.0.0 原生工具链**。示例使用本机 JIT，即运行时先把代码编译到内存再执行。文件、数据库、网络等接口的可用范围与浏览器游戏不同。查语言规则请读[语言规范](SPEC_V5_LTS.md)，制作跨平台游戏请读[游戏开发手册](GAME_DEV_MASTERCLASS_V5.md)。

<a id="start"></a>

## 一、起跑

### 1. 先看到第一行结果

在 Windows 上，安装或完整解压 [Velo Studio 5.0](../apps/velo-studio/README.md)。按 `Ctrl+N`，把下一段代码复制到空文件，按 `Ctrl+S` 存为 `main.vl`。工具栏选「JIT 秒运行」，按 `F11`，在底部控制台看结果。

每个 Velo 代码框都是一份**完整的独立程序**。练习下一课时替换文件内容即可。个别程序要读键盘输入，旁边给出了输入样例。文件示例会在工作目录创建或覆盖同名练习文件，请在新建的空目录运行，避免使用存有个人数据的目录。

<!-- expect: 星港夜跑 · 还差 2 圈 -->
```vl
let race = "星港夜跑"
let goal = 5
var laps = 0
laps = laps + 3
println(f"{race} · 还差 {goal - laps} 圈")
```

你应该看到 **星港夜跑 · 还差 2 圈**。

- `let` 给值起一个名字。`race` 保存字符串，`goal` 保存整数。双引号属于代码，输出时不会一起显示。
- `var` 声明可重新赋值的变量。先算等号右边的旧圈数加 3，再把结果放回 `laps`。把 3 改成 4 后先猜结果，再按 `F11`。
- `f"…"` 允许在花括号中计算表达式。`println` 把结果写到标准输出并换行。`#` 后的行内注释可用来记录计时单位等约定。

有终端的读者也可以在文件所在目录操作。下文用 `velo` 代表本机 5.0 可执行文件。Studio 自带工具链，若终端找不到命令，可用安装目录下 `resources/tools/velo.exe` 的完整路径。仓库构建对应 `target/release/velo.exe`。

```sh
velo --version
velo check main.vl
velo run main.vl
```

第一条应显示 `velo 5.0.0`。`check` 找出语法、名称和类型问题。`run` 才会读取键盘、写文件、打印结果。程序没输出时先看光标是否正等你输入。

### 2. 读取一个名字，再决定是否接受

运行后输入 `小雨` 并回车，程序输出 `小雨 报名成功`。再运行一次，仅按回车，观察另一条路径。

<!-- stdin: 小雨\n -->
<!-- expect: 小雨 报名成功 -->
```vl
let runner = input()
if runner == "":
    println("请输入姓名")
else:
    println(f"{runner} 报名成功")
```

`input()` 读一行，丢掉行尾换行。`==` 判断两边是否相等，得到 `true` 或 `false`。条件为真时运行 `if` 下的代码，否则运行 `else`。这里仅检测空字符串，单独输入一个空格仍有一个字符。

**排版也决定执行顺序。** 代码块以半角冒号开头，每深入一层多缩进四个半角空格。不要混用 Tab、全角空格或中文引号。`else` 与它对应的 `if` 左边对齐。

### 3. 重复做一件事

沿十米跑道每两米放一块标牌。`while` 每轮开始前检查条件，最后一次进入循环时 `meters` 为 8。

<!-- expect: 2 4 6 8 10 -->
```vl
import std.str

fn main():
    var meters = 0
    let marks: Vec[String] = Vec.new()
    while meters < 10:
        meters = meters + 2
        marks.push(f"{meters}")
    println(str.join(marks, " "))
```

结果为 `2 4 6 8 10`。如果先改为 2 再放牌，第一块在两米处。移除更新行会导致循环永远无法到达终点。调试循环时，把“哪一行让条件最终变假”写在纸上。

`Vec[String]` 是可增长的字符串列表。空列表还没有元素可供推断，所以这里显式标明元素类型。`let` 约束名字的重新绑定，列表仍可通过 `push` 增添内容。`import std.str` 引入字符串工具，`str.join` 在相邻字符串间插入空格。

### 4. 丢弃错误计时

计时器用 0 或负值标记无效记录，超过 300 秒的记录也需人工复核。把规则写成 `0 < seconds <= 300`，刚好 300 秒有效。`for` 每次把列表中的一个值交给循环体，`continue` 直接进入下一轮。

<!-- expect: 3 圈，共 178 秒 -->
```vl
let times = [61, 0, 59, -3, 58]
var count = 0
var total = 0
for seconds in times:
    if not (0 < seconds <= 300):
        continue
    count = count + 1
    total = total + seconds
println(f"{count} 圈，共 {total} 秒")
```

答案是 `3 圈，共 178 秒`。可以逐次写下累计量，找出算错的第一步。

| 读到的秒数 | 61 | 0 | 59 | -3 | 58 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 已计圈数 | 1 | 1 | 2 | 2 | 3 |
| 总用时 | 61 | 61 | 120 | 120 | 178 |

### 5. 把规则提出来，给边界写测试

上一课的条件只有一行。如果导入和统计各写一份，下次改规则就容易漏改。现在只在 `accepted` 里定义一次。

<!-- expect: 3 圈，共 178 秒 -->
```vl
from std.test import assert_eq

fn accepted(seconds: Int) -> Bool:
    return 0 < seconds <= 300

@test
fn limits():
    assert_eq(accepted(0), false)
    assert_eq(accepted(1), true)
    assert_eq(accepted(300), true)
    assert_eq(accepted(301), false)

fn main():
    limits()
    let raw = [61, 0, 59, -3, 58]
    let clean = [s for s in raw if accepted(s)]
    println(f"{len(clean)} 圈，共 {sum(clean)} 秒")
```

`fn` 定义函数。参数 `seconds` 的类型是 `Int`，`-> Bool` 表明它返回布尔值。`return` 交回结果。前几节把短脚本直接写在顶层，这里把运行步骤集中到 `main`，另外两段函数可以单独阅读和测试。

方括号里的推导式逐个检查 `raw`，只把通过的 `s` 放进新列表。`len` 和 `sum` 分别得到数量与总和，输出和上节相同。

`assert_eq` 按“实际值、期望值”的顺序比较。普通运行由 `main` 调用 `limits`。在同一目录执行 `velo test main.vl`，测试命令会发现 `@test` 并单独运行它。尝试把上界改成严格小于 300，观察哪条断言先失败，然后恢复原条件。

<a id="records"></a>

## 二、整理记录

### 6. 清点各队人数

`Map[String, Int]` 把队名映射到人数。`get` 可能查不到一个键，`??` 提供初始值。最后按指定顺序打印，保证没有报名的队也出现在结果里。

<!-- expect: 蓝队 2 人\n红队 1 人\n黄队 0 人 -->
```vl
fn main():
    let counts: Map[String, Int] = Map.new()
    for name in ["蓝", "红", "蓝"]:
        let old = counts.get(name) ?? 0
        counts.insert(name, old + 1)
    for name in ["蓝", "红", "黄"]:
        let size = counts.get(name) ?? 0
        println(f"{name}队 {size} 人")
```

蓝、红、黄三队的人数分别为 2、1、0。若要区分“登记过但人数为零”和“没有登记过”，对映射使用 `in` 检查键是否存在。对列表使用 `in` 检查元素，对字符串则检查子串。

### 7. 不把缺失值误当成有效成绩

成绩表中可能有报名但未完赛的选手。用 `struct` 把同一条记录的字段放在一起，用 `Option[Lap]` 标明“有一圈记录”或“没有”。

<!-- expect: 阿宁 58\n小雨 0 -->
```vl
struct Lap:
    seconds: Int

struct Runner:
    name: String
    best: Option[Lap]

fn show(runner: Runner):
    let seconds = runner.best?.seconds ?? 0
    println(f"{runner.name} {seconds}")

fn main():
    show(Runner("阿宁", Some(Lap(58))))
    show(Runner("小雨", none))
```

`Some` 包起一份真实记录，`none` 表示缺失。`?.` 只在记录存在时读取字段，`?? 0` 在结果缺失时才提供 0。程序依次打印 `阿宁 58` 和 `小雨 0`。**这个 0 只供展示**。若把它拿来按时间升序排名，未完赛者会排在冠军前。排名前先排除缺失的记录。

### 8. 给一批记录套用同一个规则

四名选手参加单圈挑战，60 秒以内达标，恰好 60 秒也算。先筛选，再把秒数变成领先时长。

<!-- expect: 2 人达标，最多提前 2 秒 -->
```vl
fn main():
    let limit = 60
    let times = [61, 58, 59, 65]
    let qualified = filter(times, t => t <= limit)
    let gaps = map(qualified, t => limit - t)
    if len(qualified) > 0:
        println(f"{len(qualified)} 人达标，最多提前 {max(gaps)} 秒")
```

`t => …` 定义一个短函数。它可以读取外层的 `limit`，这类函数叫闭包。`filter` 保留符合条件的元素，`map` 转换每个元素。结果为 `2 人达标，最多提前 2 秒`。把限时改成 50 秒试试。空列表上没有最大值，这里的条件会跳过输出。

### 9. 写一份记录，再读回来

`laps.txt` 的每一行代表一圈。程序写出两行，回读后既核对文件内容，也用 `glob` 检查文件名。

<!-- expect: 2 条有效记录 -->
```vl
import std.str
from std.test import assert

fn main():
    try:
        write_text("laps.txt", "61\n58\n")?
        let data = read_text("laps.txt")?
        assert(data == "61\n58\n")
        let files = glob("laps*.txt")
        assert("laps.txt" in files)
        var n = 0
        for line in data.lines():
            if line != "":
                n = n + 1
        println(f"{n} 条有效记录")
    catch message:
        println(message)
        assert(false)
```

输出 `2 条有效记录`。本例“有效”只表示非空。第 21 课会继续检查字符串能否转换为整数。

文件操作可能失败。`Result` 在成功时带着结果，在失败时带着原因。`try` 内的 `?` 取出成功值，遇到错误就把原因传给 `catch`。示例打印原因并让断言失败，这样自动检查也会注意到问题。面向用户的工具可以在这里提示改用可写目录。`data.lines()` 依赖 `std.str`，遇到“找不到匹配的静态方法实现”时先检查导入。

### 10. 做一次可核查的成绩更正

把阿宁的第二圈从 58 改为 61，保留修改前的原始列表。再把更正记录转为 JSON 文本、解析并还原，确认来回传递没有丢字段。

<!-- expect: 178 -> 181 -->
```vl
import std.json
from std.test import assert, assert_eq

@derive(Debug, Clone, Eq, Json)
struct Entry:
    runner: String
    laps: Vec[Int]

fn main():
    let original = Entry("阿宁", [61, 58, 59])
    var revised = original.clone()
    revised.laps[1] = 61
    assert_eq(original.laps[1], 58)
    let text = json.dumps(revised)
    try:
        let data = json.parse(text)?
        match Entry.from_json(data):
            case Some(roundtrip):
                assert(roundtrip == revised)
                println(f"{sum(original.laps)} -> {sum(roundtrip.laps)}")
            case none:
                println("字段与 Entry 不匹配")
                assert(false)
    catch message:
        println(message)
        assert(false)
```

结果为 `178 -> 181`。`@derive` 按需生成方法。`Debug` 便于查看字段，`Clone` 给这里的整数列表创建独立外层副本，`Eq` 用于核对两条记录，`Json` 提供数据转换。若列表中装的是引用对象，复制外层列表后，元素仍可能指向同一对象。

注意两处独立检查。文本本身可能无法解析，这时进入 `catch`。文本合法但缺少预期字段时，`Entry.from_json` 返回 `none`，由 `match` 分支处理。

<a id="algo"></a>

## 三、算法速通

先圈出题目里的**数据规模、编号起点、下标范围和操作次数**。两道都叫“区间和”的题，一道只查不改，另一道每次查询后都会修正成绩。选对结构比给同一个循环换语法更重要。

| 题目线索 | 首选做法 | 需要注意 |
| --- | --- | --- |
| 多次求固定数组的区间和 | 前缀和 | 额外留一个零，免去左端点特判 |
| 静态数组频繁查最值 | `SparseTable` | 构建 O(n log n)，非空区间查询 O(1) |
| 数据有序，要找分界或计数 | 二分 | 明确相等元素落在哪一边 |
| 点加、区间和 | `Fenwick` | 传入增量，查询时注意右端点 |
| 区间加、乘、赋值和最值 | `SegTree` | 更新顺序影响结果，检查中间值是否溢出 |
| 边只增加，随时判断连通 | `DSU` | 重复连边不会减少连通块数 |
| 每条路代价相同，求最少步数 | 广度优先搜索 | 入队时标记，防止反复添加同一顶点 |
| 局部选择影响下一步 | 动态规划 | 先写清每个状态表示的子问题 |

### 11. 先过一道标准输入题

给出两个有符号整数，输出它们的和。输入 `-7 49`，只应输出 `42`。提交到评测系统时，不打印“请输入”等额外文字。

<!-- stdin: -7 49\n -->
<!-- expect: 42 -->
```vl
let a, b = scan.i64(2)
println(a + b)
```

`scan.i64(2)` 读两个以空白分隔的整数，直接解包。这里的 `2` 是编译时常量。`Int` 是有符号 64 位整数。读题时既要检查单个数的范围，也要算出总和、乘积等中间值的上界。

### 12. 一行数据有多少个数

输入一整行 `61 59 58`，输出最小值、排序后居中的元素、最大值。例子得到 `58 59 61`。

<!-- stdin: 61 59 58\n -->
<!-- expect: 58 59 61 -->
```vl
let times = input_ints()
let order = sorted(times)
if len(order) > 0:
    let middle = len(order) / 2
    println(f"{order[0]} {order[middle]} {order[len(order)-1]}")
else:
    println("empty")
```

列表下标从 0 开始，末项在 `len(order) - 1`。`sorted` 返回独立列表，原地排序则使用 `sort`。两个整数相除会向零截断。若长度是偶数，这段程序取中间两项中靠右的一个。例如输入 `1 3 5 7` 时取 5。要求算术中位数时需另算中间两项的平均值。

| 输入长什么样 | 使用的接口 |
| --- | --- |
| 整行姓名，内部可有空格 | `input()` |
| 一个整数、浮点数或短字符串 | `input_int()`、`scan.f64()`、`scan.str()` |
| 一行未知数量的整数 | `input_ints()`，空行得到空列表 |
| 已知有 n 项，可能跨多行 | `FastScanner.ints(n)`，或循环读 n 次整数 |
| 输入可能提前结束，想自行报告错误 | `FastScanner.try_int()`，区分 `Ok(Some(value))`、`Ok(none)` 和 `Err` |

刚读完一个词元，如果本行只剩空白，接着调用 `input()` 或 `input_ints()` 会跳到下一行。下一行本身是空行时会保留它。如果本行还有数据，就从剩余部分读取，`input()` 还会保留开头的空格。`std.io.read_line()` 直接读取当前位置到行尾的内容，紧接换行时会读到空字符串。固定格式的题目可以统一按词元读取，减少混用时的偏差。

### 13. 一次处理，回答多次区间和查询

第一行是记录数 n 和查询数 q，接下来的 n 个数是每圈用时，后面 q 组数是起止圈号。题目从 1 开始编号，两个端点都算。输入如下。

```text
3 3
61 58 59
1 3
1 2
2 2
```

<!-- stdin: 3 3\n61 58 59\n1 3\n1 2\n2 2\n -->
<!-- expect: 178\n119\n58 -->
```vl
from std.io import FastScanner, FastWriter

fn main():
    let sc = FastScanner.stdin()
    let out = FastWriter.stdout()
    let n, q = sc.next_i64(2)
    var prefix = [0]
    for i in 0..n:
        prefix.push(prefix[i] + sc.next_int())
    for i in 0..q:
        let l, r = sc.next_i64(2)
        out.writeln_i64(prefix[r] - prefix[l - 1])
    out.flush()
```

`0..n` 包含 0，不含 n。定义 `prefix[k]` 为前 k 圈总用时，读完三圈时数组为 `[0, 61, 119, 178]`。从第 l 圈到第 r 圈，就从前 r 圈扣掉前 l−1 圈。最后一问只查第二圈，用 119 减 61，得到 58。

程序依次输出三行 `178`、`119`、`58`。题目须保证 `1 <= l <= r <= n`。总时间 O(n + q)，额外空间 O(n)。大量输出时把结果交给 `FastWriter`，循环后调用 `flush()`。需要交互等待输入时也应先刷新。

### 14. 排序后二分，同一成绩有多少人

成绩越小越好。两名选手都用了 59 秒，应获并列第几？

<!-- expect: 2 人并列第 2 名 -->
```vl
from std.algo import lower_bound, upper_bound
from std.test import assert_eq

fn main():
    var times = [61, 59, 58, 59, 66]
    sort(times)
    let first = lower_bound(times, 59)
    let after = upper_bound(times, 59)
    assert_eq(lower_bound(times, 70), len(times))
    assert_eq(upper_bound(times, 60), lower_bound(times, 60))
    println(f"{after - first} 人并列第 {first + 1} 名")
```

升序结果为 `[58, 59, 59, 61, 66]`。第一处不小于 59 的位置是 1，第一处大于 59 的位置是 3。两个位置相减得到人数 2，起点下标加一得到名次 2。完整输出为 `2 人并列第 2 名`。

不存在的成绩会得到相同的左右边界。如果要显示名次，请先检查人数是否大于 0。查找大于所有元素的值时，边界可以等于列表长度，不能直接拿它当下标。排好序后，每次查找耗时 O(log n)。

### 15. 修正一个数，继续查询

裁判把第二圈的 58 秒改成 61 秒。若继续使用固定前缀和，从第二圈开始的所有前缀都要修正。树状数组能把单点增量更新和区间求和都控制在 O(log n)。

<!-- expect: 178\n181\n120 -->
```vl
from std.algo import Fenwick

fn main():
    var tree = Fenwick.from_vec([61, 58, 59])
    println(tree.prefix_sum(3))
    tree.add(1, 3)
    println(tree.range_sum(0, 3))
    println(tree.range_sum(1, 3))
```

输出依次是 `178`、`181`、`120`。`add(1, 3)` 的两个参数分别代表下标和**增量**。如果裁判给的输入是新值 61，先算 61−58。`prefix_sum(3)` 累加前三项，`range_sum(1, 3)` 只累加下标 1 和 2 的两项。

### 16. 批量校准时间

现在所有圈先加一秒，再把第一圈改成 60。用一棵线段树同时维护总和、最小值和最大值。

<!-- expect: 181 62\n179 59 -->
```vl
from std.algo import SegTree
from std.test import assert_eq

fn main():
    var tree = SegTree.new([61, 58, 59])
    tree.range_add(0, 3, 1)
    println(f"{tree.range_sum(0, 3)} {tree.range_max(0, 3)}")
    tree.range_affine(0, 1, 0, 60)
    assert_eq(tree.range_sum(1, 1), 0)
    println(f"{tree.range_sum(0, 3)} {tree.range_min(0, 3)}")
```

第一行是 `181 62`，第二行是 `179 59`。`range_affine(l, r, k, b)` 把每个选中的 x 改成 kx+b。取 k=0 就能整段赋值为 b。这里的区间统一采用 **[l, r)**。空区间求和为零，求最值则需要非空区间。每次更新或查询耗时 O(log n)。

### 17. 从组队关系推断队伍

0 与 1 同队，1 与 2 同队，3 与 4 同队。问全场有多少支队，0 号所在队有几人。

<!-- expect: 2 队，0 号所在队有 3 人 -->
```vl
from std.algo import DSU
from std.test import assert

fn main():
    var teams = DSU.new(5)
    teams.union(0, 1)
    teams.union(1, 2)
    teams.union(3, 4)
    assert(teams.connected(0, 2))
    assert(not teams.union(2, 0))
    println(f"{teams.components()} 队，0 号所在队有 {teams.size(0)} 人")
```

结果是 `2 队，0 号所在队有 3 人`。每个人起初各自成队。`union` 只在两个不同集合合并时返回真。重复声明 2 与 0 同队不会改变人数。并查集适合不断合并集合，不能从代表元推导两点间最短路径。

### 18. 用队列找最少路段

把补给站看成顶点，邻接表第 i 行列出从 i 可以直接抵达的站。每条路都算一步，站 4 只有一条返回自身的路。问题是从站 0 到站 3 和站 4 各要走几步。

<!-- expect: 2\n-1 -->
```vl
from std.collections import Deque

fn distance(adj: Vec[Vec[Int]], start: Int, goal: Int) -> Int:
    var steps = [-1 for i in 0..adj.len()]
    let q = Deque[Int].new()
    steps[start] = 0
    q.push_back(start)
    while q.len() > 0:
        match q.pop_front():
            case Some(u):
                if u == goal:
                    return steps[u]
                for v in adj[u]:
                    if steps[v] == -1:
                        steps[v] = steps[u] + 1
                        q.push_back(v)
            case none:
                break
    return -1

fn main():
    let roads = [[1, 2], [0, 3], [0, 3], [1, 2], [4]]
    println(distance(roads, 0, 3))
    println(distance(roads, 0, 4))
```

队列左端取出，右端加入，所以离起点越近的顶点越先出队。访问站 0 后，队列是 1、2。访问站 1 时发现站 3，把它的步数设为 2。访问站 2 时看到站 3 已有步数，直接跳过。最终两行结果依次为 `2` 和 `-1`，后者表示不可达。若起点等于终点，第一次出队就会返回 0。

在顶点编号合法的前提下，每个顶点最多入队一次，每条邻接记录最多检查一次。时间 O(V + E)，除输入外空间 O(V)。路段有不同耗时时，最少路段和最短时间可能对应不同路线。

### 19. 奖励站不能连续选，如何得分最高

每经过一站，可以得分或放弃。得分后下一站必须放弃。可以一站也不选。分数是 `[4, 5, 2, 4]`，先猜最大值。

<!-- expect: 9 -->
```vl
from std.test import assert_eq

fn best(points: Vec[Int]) -> Int:
    var older = 0
    var last = 0
    for score in points:
        let next = max(last, older + score)
        older = last
        last = next
    return last

fn main():
    let empty: Vec[Int] = Vec.new()
    assert_eq(best(empty), 0)
    assert_eq(best([-4, -2]), 0)
    assert_eq(best([3, 5, 3]), 6)
    println(best([4, 5, 2, 4]))
```

读到当前站时，`last` 代表前一站为止能拿到的最高分，`older` 代表再往前一站为止的最高分。跳过就保留 `last`，拿分就从 `older` 加上当前分数，二者取大。按顺序得到 4、5、6、9，答案为 9。先计算 `next` 再更新两个旧值，才能保留上一轮的状态。时间 O(n)，额外空间 O(1)。

**赛前自查。** 把第 13 课的数据换成一个数和一次单点查询，给第 14 课全相等的数，再把第 18 课的终点改为起点。小样例过了再扩大规模。更多题型可查[区间结构、并查集与树链剖分](../stdlib/ALGO.md)及[快速读写](../stdlib/IO.md)。

<a id="tables"></a>

## 四、从 CSV 到 Excel，再到矩阵

### 20. 把 CSV 表头对上结构体

运营同学发来的表格把姓名排在第一列，程序希望先读编号。姓名里还有逗号。手工按逗号切开会把一个人拆成两列。

<!-- expect: 001 阿宁,蓝队 178 -->
```vl
import std.csv
from std.test import assert_eq

struct ResultRow:
    id: String
    name: String
    time: Int
    checked: Bool

fn main():
    let rows = [["name", "checked", "id", "time", "note"],
                ["阿宁,蓝队", "true", "001", "178", "OK"],
                ["小雨", "0", "002", "181", "待复核"]]
    csv.write("laps.csv", rows)
    let table = csv.read("laps.csv")
    assert_eq(table.len(), 2)
    assert_eq(table.int_at(1, "time"), 181)
    let results = csv.read_as[ResultRow]("laps.csv")
    for r in results:
        if r.checked:
            println(f"{r.id} {r.name} {r.time}")
```

打开 `laps.csv`，观察姓名字段两侧的引号。`csv.read` 得到一张只读表，`len()` 不含表头，第 0 行是第一条数据。`read_as[ResultRow]` 按字段名精确匹配，忽略额外的 `note` 列。编号用 `String` 才能保留前导零。`checked` 列接受 `true`、`false`、`1`、`0`。这里只打印已核对记录，结果是 `001 阿宁,蓝队 178`。

直接映射适用于格式已经检查过的普通结构体。字段类型可用 `String`、`Int`、`UInt`、`Float` 和 `Bool`。缺列或数字格式有误会使直接转换终止，接收外部文件时先做下一课的逐项检查。

### 21. 指出坏记录，继续处理其余行

有位选手未出发，表里填了 `DNS`。我们希望记录这件事，保留另两人的成绩。

<!-- expect: 第 2 条成绩不是整数\n有效 2 条 -->
```vl
import std.csv
import std.str
from std.test import assert

fn main():
    try:
        csv.try_write("review.csv", [["time"], ["178"], ["DNS"], ["181"]])?
        let table = csv.try_read("review.csv")?
        var accepted = 0
        for i in 0..table.len():
            let raw = table.try_get(i, "time")?
            match str.parse_int(raw):
                case Ok(value):
                    if value > 0:
                        accepted = accepted + 1
                case Err(_):
                    println(f"第 {i + 1} 条成绩不是整数")
        println(f"有效 {accepted} 条")
    catch message:
        println(message)
        assert(false)
```

第一行报告 `第 2 条成绩不是整数`，第二行输出 `有效 2 条`。`try_read` 检查整张表的结构，`try_get` 检查行号和列名，`str.parse_int` 只处理一个单元格。解析失败在当前循环中处理，所以不会丢掉后面的有效记录。这里的“第 2 条”指记录序号，表头和引号内换行不计入记录数。真实导入时还要为零、负值和过大读数设计明确的处理规则。

### 22. 转交给 Excel 用户

从 CSV 读取表头和每条记录，写入名为“成绩”的工作表，再重新打开验证行数和单元格。

<!-- expect: 001 178\n002 181 -->
```vl
import std.csv
import std.excel
from std.test import assert, assert_eq

fn main():
    try:
        let rows = [["id", "time"], ["001", "178"], ["002", "181"]]
        csv.try_write("entries.csv", rows)?
        let table = csv.try_read("entries.csv")?
        var export_rows = [table.headers()]
        for i in 0..table.len():
            export_rows.push(table.row(i))
        excel.try_write_sheet("entry-report.xlsx", "成绩", export_rows)?
        let saved = excel.try_read_sheet("entry-report.xlsx", "成绩")?
        assert_eq(saved.len(), table.len())
        for i in 0..saved.len():
            let code = saved.try_get(i, "id")?
            let seconds = saved.try_get(i, "time")?
            println(f"{code} {seconds}")
    catch message:
        println(message)
        assert(false)
```

在 `entry-report.xlsx` 中应看到 `001 178` 与 `002 181` 两条记录。`write_sheet` 和 `try_write_sheet` 会创建或替换整个 XLSX 文件，使用新的输出文件名，避免覆盖旧工作簿。这里按文本写入，能保留编号。读取后要计算可以调用 `int_at`，或者在验证后用 `excel.read_sheet_as[T]` 转为记录。

### 23. 用一行罚时校正两个人的成绩

两行各代表一名选手，三列是三圈用时。计时设备出错，第二圈统一补 3 秒。把规则写成长度为 3 的数组，然后把每行加起来。

<!-- expect: f64 2 1\n阿宁 -->
```vl
import std.num
from std.test import assert_near

fn main():
    let times = num.array([61, 58, 59, 60, 61, 60]).reshape([2, -1])
    let penalties = num.array([0, 3, 0])
    let adjusted = times + penalties
    let weights = num.ones([3, 1])
    let totals = adjusted @ weights
    assert_near(adjusted.at([0, 1]), 61.0, 0.000001)
    assert_near(totals[0], 181.0, 0.000001)
    assert_near(totals.at([-1, 0]), 184.0, 0.000001)
    println(f"{totals.dtype()} {totals.shape()[0]} {totals.shape()[1]}")
    let names = ["阿宁", "小雨"]
    let winner = (totals * -1).argmax()
    println(names[winner])
```

逐步检查形状，往往比盯着长表达式更容易发现问题。

| 变量 | 形状 | 含义 |
| --- | --- | --- |
| `times` | 2 × 3 | 六个数按行排列，`-1` 让库推断列数 |
| `penalties` | 3 | 按末维对齐，把 `[0, 3, 0]` 广播到每一行 |
| `adjusted` | 2 × 3 | 第二列变成 61 和 64 |
| `weights` | 3 × 1 | 三行全是 1 |
| `totals` | 2 × 1 | 矩阵乘法得到 181 和 184 |

`*` 逐元素相乘，`@` 做矩阵乘法。`at([行, 列])` 使用坐标，`[i]` 使用扁平下标。`argmax()` 返回首次最大值的扁平位置。先乘 −1 再求最大位置即可找出最短用时。这里只有一列，扁平位置恰好与选手下标一致。程序输出 `f64 2 1` 和 `阿宁`。更换数据时，检查姓名顺序、列数和并列成绩的处理规则。

### 24. 为什么换成双精度也找不回一秒

`std.num` 默认用 f64 连续存储，需要单精度时有 `array32` 和 `astype32()`。下面的断言展示了把 16,777,217 存入 f32 的结果。

<!-- expect: f32 f64 -->
```vl
import std.num
from std.test import assert_near

fn main():
    let x = num.array32([16777217.0])
    let y = x.astype64()
    assert_near(x[0], 16777216.0, 0.0)
    assert_near(y[0], 16777216.0, 0.0)
    let raw = num.array([16777217.0])
    assert_near(raw[0], 16777217.0, 0.0)
    println(f"{x.dtype()} {y.dtype()}")
```

输出为 `f32 f64`。从 f32 转成 f64 时，能保留下来的是当时的 16,777,216。若要精确记录圈数、编号和毫秒计时，优先保留原始整数，只在计算需要时转换。分数和均值涉及浮点运算时，用与业务精度对应的容差检查结果。这里故意用零容差检验可以精确表示的整数。

<a id="images"></a>

## 五、用 std.img 修图、切帧、打图集

### 25. 从一张原图导出封面和缩略图

这一课按 Pillow 用户熟悉的顺序进行。先创建素材，再打开图片、裁切、调色、加标题、保存缩略图。只需 Velo 自带的 `std.img`。练习中先生成一张有月亮和海面的原图，拿到真实照片后，可以保留打开和后续处理步骤，按新图尺寸调整裁切范围。

<!-- expect: 原图 480x240\n缩略图 160x90 -->
```vl
from std.img import Image, hex
from std.test import assert_eq

fn main():
    let backdrop = Image.new(480, 240, hex("#142745"))
    backdrop.draw_circle(355, 70, 36, hex("#ffe792"))
    backdrop.draw_rect(0, 175, 480, 65, hex("#165763"))
    backdrop.save("harbor.png")

    let photo = Image.open("harbor.png")
    let cover = photo.copy().crop(32, 3, 416, 234)
    cover.brightness(6).contrast(8.0).sharpen()
    cover.draw_text("星港夜跑", 30, 78, 42, hex("#f4ffff"))
    cover.save("cover.png")
    cover.copy().thumbnail(160, 160).save("thumb.png")

    let small = Image.open("thumb.png")
    assert_eq(photo.get_pixel(355, 70), hex("#ffe792"))
    assert_eq(cover.width(), 416)
    println(f"原图 {photo.width()}x{photo.height()}")
    println(f"缩略图 {small.width()}x{small.height()}")
```

运行后在当前目录找三张 PNG。`harbor.png` 是 480 × 240 的原图，`cover.png` 是 416 × 234 的横版封面，`thumb.png` 是 160 × 90 的缩略图。打开前两张，比较月亮的位置和文字是否出现在正确的文件中。

1. 图片左上角为原点，向右增加 x，向下增加 y。`crop` 的后两个参数表示宽、高。横向从 32 开始取 416 像素，原图左右各舍弃 32 像素。
2. **链式编辑会修改当前图像。** `photo.copy()` 保留原图。`brightness(6)` 增加 RGB 通道值，`contrast(8.0)` 按百分比调节对比度。最后再叠加文字，避免滤镜影响字的边缘。
3. 原图为 480 × 240，裁出的封面为 416 × 234，比例为 16∶9。`thumbnail(160, 160)` 将这张封面等比缩小到 160 × 90。需要指定精确尺寸时用 `resize`，像素画常用 `"nearest"` 防止相邻色块混合。
4. 外部图片可能损坏或缺失，改用 `Image.try_open` 和 `try_save`，用第 9 课的错误处理方式给出路径和原因。透明图层宜保存为 PNG，JPEG 不保留透明度。

### 26. 绿幕去色、按网格切帧、生成带索引图集

一张 32 × 16 的横条放两枚站点标记。绿色背景在进入游戏前应变透明。再从蓝色标记导出图标，供 Windows 打包使用。

<!-- expect: 图集含 2 帧 -->
```vl
from std.img import Image, hex
from std.test import assert, assert_eq
import std.json

fn main():
    let strip = Image.new(32, 16, hex("#00ff00"))
    strip.draw_rect(3, 3, 10, 10, hex("#ffb347"))
    strip.draw_circle(24, 8, 5, hex("#538aff"))
    let frames = strip.remove_color("#00ff00", 1).split_grid(2, 1)
    assert_eq(frames[0].get_pixel(0, 0) % 256, 0)
    assert_eq(frames[1].get_pixel(8, 8), hex("#538aff"))
    let icon = frames[1].copy().resize(128, 128, "nearest")
    icon.save_ico("runner.ico", [16, 32, 64, 128])
    let sheet = Image.pack_spritesheet(frames, padding: 2)
    try:
        sheet.try_save("markers.png")?
        let index = read_text("markers.json")?
        assert_eq(index, sheet.frames_json())
        let doc = json.parse(index)?
        match doc.get("frames"):
            case Some(items):
                assert_eq(items.len(), 2)
                println(f"图集含 {items.len()} 帧")
            case none:
                assert(false)
    catch message:
        println(message)
        assert(false)
```

程序打印 `图集含 2 帧`，同时写出 `runner.ico`、`markers.png` 和 `markers.json`。把图标用在 Studio 游戏模板中时，将它复制到工程根目录并命名为 `app.ico`。

- 颜色写成 `0xRRGGBBAA`，末字节是透明度。除以 256 取余得到这个字节。第一条像素断言检查左上角完全透明，第二条确认蓝色图心没被误删。
- `remove_color` 分别比较 R、G、B 三个通道。三个差值都不超过容差 1 才会去色。若主体也含有接近的绿色，先缩小容差或改用透明源图。
- `split_grid(2, 1)` 表示两列一行，要求宽高能被各自格数整除。按行读取，先左后右。放大图标时先复制第二帧，图集中的原帧仍然是 16 × 16。
- `pack_spritesheet` 会重新排布图片。JSON 中每帧的 `index` 对应原输入顺序，`x, y, w, h` 指向去掉间距的实际像素区。绘制时按索引取矩形，不能假设仍排成一行。若还要裁切或缩放单帧，应在打包前完成。

[旗舰游戏的图集脚本](../examples/games/velo_defender_5/tools/atlas.vl) 展示了另一种做法。先把素材缩放到统一尺寸，再逐个贴到固定网格，这样引擎可以直接按列数和行数取帧。

<a id="services"></a>

## 六、把数据交给数据库、存档和 HTTP

### 27. std.db 按键保存，按字段查找

比赛结束后要找出 180 秒内完赛的人。用 `LocalDb` 打开一个本地键值库，表名为 `finish`，键是编号，值是 JSON 记录。以下练习使用独立的 `race.redb`，里面不应有其他选手记录。

<!-- expect: 达标者 001 -->
```vl
from std.db import LocalDb
from std.test import assert, assert_eq

@derive(Json)
struct Record:
    seconds: Int
    team: String

fn main():
    try:
        let db = LocalDb.try_open("race.redb")?
        db.begin()?
        db.put_json("finish", "001", Record(178, "蓝"))?
        db.put_json("finish", "002", Record(181, "红"))?
        db.commit()?
        db.begin()?
        let removed = db.delete("finish", "001")?
        assert(removed)
        db.rollback()?
        db.close()?

        let saved = LocalDb.try_open("race.redb")?
        let ids = saved.query("finish", "seconds", "<=", 180)?
        assert_eq(ids.len(), 1)
        println(f"达标者 {ids[0]}")
        saved.close()?
    catch message:
        println(message)
        assert(false)
```

应输出 `达标者 001`。第一次事务提交了两条成绩，第二次事务删除其中一条又回滚。关库后重开，仍能查到 001。

`begin` 到 `commit` 之间可以更新多张表。要放弃本次更改时调用 `rollback`。`query` 会扫描 JSON 记录，返回满足条件的**键**，按键顺序排列。大量请求只查同一个编号时，直接用 `get`。它返回 `Result[Option[String], String]`，外层区分读取成败，内层区分键存在与否。

### 28. std.save 保存整个进度并撤回

如果只想恢复一位选手上次停下的位置，用一个存档槽即可。派生 `Save` 提供实例的 `save` 和类型上的 `load`。回滚时让 `SaveFile` 使用同一个槽名和目录。

<!-- expect: 已撤回到第 2 圈，积分 36 -->
```vl
from std.save import SaveFile
from std.test import assert, assert_eq

@derive(Eq, Save)
struct Progress:
    lap: Int
    points: Int

fn main():
    try:
        let first = Progress(2, 36)
        first.save("night", directory: "practice")?
        Progress(3, 59).save("night", directory: "practice")?
        let current = Progress.load("night", directory: "practice")?
        assert_eq(current.points, 59)
        SaveFile.rollback("night", directory: "practice")?
        let before = Progress.load("night", directory: "practice")?
        assert(before == first)
        println(f"已撤回到第 {before.lap} 圈，积分 {before.points}")
    catch message:
        println(message)
        assert(false)
```

输出 `已撤回到第 2 圈，积分 36`。查看 `practice` 目录，主文件名为 `slot-night.sav`，上一代有效备份带 `.bak` 后缀。连续保存两次后，旧进度只能向前恢复一代。更长历史应单独设计多个槽位或数据库记录。

- `SaveFile.load` 在主档损坏时尝试备份。若主档和备份都不可用，错误可以交给调用者。`load_or` 适合愿意接受默认状态的设置项。重要进度读档失败时，先保留原文件并报告问题，避免用初始值覆盖。
- 编码后的数据上限为 1 MiB。校验用于发现损坏，`key` 只提供轻量混淆，口令等敏感数据另行保管。更改结构体字段时先计划如何读取旧版。
- 原生程序未显式指定目录时，可用绝对路径环境变量 `VELO_SAVE_DIR` 隔离项目，或用 `SaveFile.path` 查询实际位置。多个 JIT 程序可能共用启动器，槽名要能区分项目。

### 29. std.http 在本机实测 GET、POST 和 404

这次把成绩提供给另一段程序。服务端和客户端都在下面的代码中，机器只需允许本机回环通信，无需账号和互联网。服务端绑定 `127.0.0.1`，端口传 0，让操作系统分配可用端口。

<!-- expect: GET 200\nPOST 200\n缺少路由 404 -->
```vl
import std.http
import std.async as jobs
from std.http import HttpServer, json
from std.test import assert, assert_eq

fn query(host: String) -> Result[Int, String]:
    let response = http.try_get(host + "/times")?
    let data = response.try_json()?
    assert_eq(data.stringify(), "[178,181]")
    return Ok(response.status)

fn send(host: String) -> Result[Int, String]:
    let response = http.try_post(host + "/review", json: ["001", "蓝队"])?
    let data = response.try_json()?
    assert_eq(data.stringify(), "[\"001\",\"蓝队\"]")
    return Ok(response.status)

fn main():
    let server = HttpServer.new()
    server.get("/times", req => json([178, 181]))
    server.post("/review", req => req.json())
    try:
        let listener = server.bind(0)?
        let host = f"http://127.0.0.1:{listener.port()}"
        let get_job = jobs.spawn(lambda () => query(host))
        assert_eq(server.serve_once(listener)?, 200)
        let code = get_job.join()?
        println(f"GET {code}")

        let post_job = jobs.spawn(lambda () => send(host))
        assert_eq(server.serve_once(listener)?, 200)
        let submitted = post_job.join()?
        println(f"POST {submitted}")

        let missing = jobs.spawn(lambda () => http.get(host + "/absent").status)
        assert_eq(server.serve_once(listener)?, 404)
        println(f"缺少路由 {missing.join()}")
    catch message:
        println(message)
        assert(false)
```

顺序输出 `GET 200`、`POST 200`、`缺少路由 404`。程序会核对查询结果和带中文的回传数据。

理解这段程序，关键是看谁在等待谁。`jobs.spawn` 让另一个任务发送请求。主线程调用一次 `serve_once`，接收并回复一次请求，最后调用 `join` 取回客户端结果。如果先在主线程等待客户端结束，客户端又在等待主线程回复，两边都会卡住。需要增加一个请求时，也要安排对应的一次服务。

真实服务中分三步判断成功。先处理 `try_get` 或 `try_post` 的连接错误，再看响应的 `status`，最后通过 `try_json` 和字段检查确认内容。404 表示对方已经返回 HTTP 响应。这个例子的 POST 路由只回传自己生成的合法 JSON，接收外部请求时要检查正文和业务字段。大文件可用 `http.download`，参阅[本机下载与 WebSocket 用例](../examples/stdlib_tests/http.vl)。

<a id="ai"></a>

## 七、给角色设定动作与决策

### 30. 有限状态机处理重复发令

计时芯片有三个状态。准备就绪可以起跑，跑动中可以完赛，完赛后可以复位。起跑信号有时会重复发送。

<!-- expect: running\nrunning\nfinished\nready -->
```vl
from std.ai import FSM

fn main():
    let chip = FSM.new("ready")
    chip.on("ready", "start", "running")
    chip.on("running", "finish", "finished")
    chip.on("finished", "reset", "ready")
    for event in ["start", "start", "finish", "reset"]:
        println(chip.send(event))
```

每条 `on` 依次写当前状态、事件和目标状态。实际输出依次为 `running`、`running`、`finished`、`ready`。第二次 `start` 到达时，当前状态没有对应的转换，因此保持不变。给不同选手分别创建自己的状态机，避免一人完赛后全队一起停表。

### 31. 行为树让补给站决定先做什么

状态机回答“现在处于什么状态”，行为树回答“这一刻按什么顺序尝试动作”。补给站遇到口渴的选手先递水，其他时候等待。

<!-- expect: 等待\n补水 -->
```vl
from std.ai import Condition, Action, Sequence, Selector
from std.test import assert

class Station:
    thirsty: Bool

impl Station:
    fn offer(self) -> Bool:
        println("补水")
        return true

    fn wait_here(self) -> Bool:
        println("等待")
        return true

fn main():
    var station = Station(false)
    let serve = Sequence([Condition(lambda () => station.thirsty),
                          Action(lambda () => station.offer())])
    let root = Selector([serve, Action(lambda () => station.wait_here())])
    assert(root.tick())
    station.thirsty = true
    assert(root.tick())
```

`class` 声明一个对象，`impl` 给它添加方法，方法里的 `self` 指向当前对象。`lambda () => …` 表示一个无参数回调。构树时传入回调，每次调用 `tick()` 才去读最新的 `thirsty`。

`Sequence` 在某一步失败时立即停止。`Selector` 遇到首个成功分支就停止。因此第一次输出 `等待`，第二次输出 `补水`。若递水动作返回 `false`，选择器还会尝试等待。做游戏时可把“目标可见、弹药足够、执行射击”写成同样的序列。

### 32. 用反馈选择路线

在模拟赛道上，状态 0 是起点，1 是中转站，2 是终点。路线 0 直接拿 6 分。路线 1 先扣 1 分，到中转站再拿 10 分。`QLearningAgent` 给每个“状态、动作”组合维护一个估值。

<!-- expect: 选择路线 1 -->
```vl
from std.ai import QLearningAgent
from std.test import assert, assert_eq, assert_near

fn main():
    let agent = QLearningAgent.new(3, 2, alpha: 0.5, gamma: 0.9, seed: 5)
    for i in 0..60:
        agent.train(1, 0, 10.0, 2, terminal: true)
        agent.train(0, 0, 6.0, 2, terminal: true)
        agent.train(0, 1, -1.0, 1)
    assert_near(agent.q_value(0, 1), 8.0, 0.000001)
    try:
        agent.save("routes.bin")?
        let saved = QLearningAgent.load("routes.bin")?
        assert_eq(saved.best_action(0), 1)
        println(f"选择路线 {saved.best_action(0)}")
    catch message:
        println(message)
        assert(false)
```

程序输出 `选择路线 1`。折扣系数为 0.9，中转路线的估值趋近 −1 + 0.9 × 10 = 8，高于直达路线的 6。把折扣改为 0.5 时，中转路线只值 4 分。可以连同期望值和最佳动作一起改，验证策略是否反转。

训练样本由程序明确提供，`terminal: true` 表示这一步结束，不再计入后续奖励。`best_action` 选当前估值最高的动作。需要探索时可使用 `choose_action`。选择固定随机种子便于重现实验。这里用 `routes.bin` 保存策略并重读，检查保存前后选择一致。

### 33. 一次更新大量角色

如果一次更新只用到少数字段，可以试试 `@soa`。它让结构体列表按字段分列存储，仍按普通下标读写。

<!-- expect: 10 30 -->
```vl
@soa
struct Track:
    meter: Int
    speed: Int

fn main():
    var runners = [Track(0, i + 1) for i in 0..3]
    for tick in 0..10:
        for i in 0..runners.len():
            runners[i].meter = runners[i].meter + runners[i].speed
    println(f"{runners[0].meter} {runners[2].meter}")
```

运行十步后第一名和第三名模拟选手分别前进 10 米、30 米，打印 `10 30`。此例的速度单位是米每步。接入真实游戏时，要明确采用固定模拟步还是按实际秒数更新。`@soa` 只改变列表的布局，实际提速取决于访问模式和工作量，比较前后结果与耗时可参考[实体布局实测](../benchmarks/V5_GAME.md)。

<a id="finish"></a>

## 八、交付一份可核对的比赛资料

### 34. 生成名单、冠军卡和 PDF

把这一整段保存为 `main.vl`。运行后用系统解压工具打开当前目录的 `night.zip`。请在练习目录运行，已有同名文件请事先另存。

<!-- expect: 冠军 阿宁，178 秒\n已核对 night.zip -->
```vl
import std.fs
import std.csv
import std.num
import std.pdf
import std.zip as archive
from std.pdf import PdfDoc
from std.img import Image, hex
from std.test import assert, assert_eq

struct Finish:
    name: String
    seconds: Int

fn main():
    try:
        let dir = fs.make_temp_dir()?
        let data = fs.join(dir, "times.csv")
        let card = fs.join(dir, "winner.png")
        let report = fs.join(dir, "report.pdf")
        defer:
            fs.remove_file(data)
            fs.remove_file(card)
            fs.remove_file(report)
            fs.remove_dir(dir)
        let rows = [["name", "seconds"], ["小雨", "181"], ["阿宁", "178"]]
        csv.try_write(data, rows)?
        let results = csv.read_as[Finish](data)
        assert(results.len() > 0)
        let times = num.array([r.seconds for r in results])
        let best = results[(times * -1).argmax()]
        let title = f"冠军 {best.name}，{best.seconds} 秒"
        let panel = Image.new(420, 100, hex("#142745"))
        panel.draw_text(title, 24, 30, 28).try_save(card)?
        PdfDoc.new().add_page().draw_text(title).save(report)?
        assert_eq(pdf.page_count(report)?, 1)
        assert(title in pdf.extract_text(report)?)
        archive.compress(dir, "night.zip")?
        assert_eq(archive.read_entry("night.zip", "times.csv")?, read_text(data)?)
        let png = archive.read_bytes("night.zip", "winner.png")?
        assert(png.len() > 8 and png[0] == 137 and png[1] == 80)
        let doc = archive.read_bytes("night.zip", "report.pdf")?
        assert(doc.len() > 4 and doc[0] == 37 and doc[1] == 80)
        println(title)
        println("已核对 night.zip")
    catch message:
        println(message)
        assert(false)
```

控制台第一行应是 `冠军 阿宁，178 秒`，第二行是 `已核对 night.zip`。逐项检查三个文件。

| 文件 | 打开后应该看到什么 | 程序检查了什么 |
| --- | --- | --- |
| `times.csv` | 小雨 181 秒，阿宁 178 秒 | ZIP 内的文本和写出的 CSV 完全相同 |
| `winner.png` | 深蓝底色、白色冠军名与用时 | 归档中的图像非空，开头字节符合 PNG 特征 |
| `report.pdf` | 一页，冠军姓名和用时和图片一致 | 原 PDF 页数和提取出的文字，以及归档内容的起始字节 |

**把数据和展示分开。** 只计算一次冠军，然后让图片、PDF 和控制台共用 `title`。图片的原点在左上方，PDF 文字以左下方为坐标原点，纵坐标指定文字基线。以后要加队名，优先改数据记录和标题生成处。

**控制文件范围。** 程序创建单独的临时目录，只把本次生成的文件放进去。`defer` 登记离开作用域时执行的清理操作。ZIP 放在目录之外，打包时不会把自己、源代码或其他用户文件装进去。

**独立练习。** 第一轮，把两名选手改成相同用时，预测谁会被选中。第二轮，要求并列冠军都出现在成绩单里，可以先求最小用时，再收集所有等于它的记录。第三轮，把第 21 课的坏数据处理放在导入步骤前。如果没有任何有效记录，就停止生成冠军卡并给出原因。每轮先给出一个具体输入和预期结果，再改程序。

<a id="studio"></a>

## 九、在 Velo Studio 5.0 里缩短验证时间

### 用一组样例抓住边界错误

1. 按 `Ctrl+Shift+N`，选择「算法题」，输入工程名并选择可写的父目录。打开入口文件，用第 13 课替换内容，按 `Ctrl+S` 保存。
2. 在 JIT 模式下按 `F9` 做静态检查，按 `F11` 编译并运行。在控制台输入第 13 课的五行样例。单次手工验算通过后，在左侧试管面板保存这组输入和三行输出。
3. 再保存一组单元素输入。三行依次为 `1 1`、`-7`、`1 1`，期望输出 `-7`。点「一键对拍」，第一组能查区间长度，第二组能查负值和最小规模。若结果为 WA，先看首处差异和多出的空格。
4. 需要逐步观察时，在行号左边设置断点，把样例输入保存为文本文件，在「运行 → 选择调试输入文件」指定它，再按 `F5`。观察第一次查询前的 `prefix` 是否从 0 开始。`Shift+F5` 停止当前任务。

样例面板使用 `--fast` 编译，运行的程序具有本地文件访问能力。只运行可信代码。先在默认模式确认所有下标合法，再做性能比较。JIT 计时包含编译开销，分析长任务可用工具栏火焰图查看热点。

### 做素材工具与游戏

「新建工程」有 2D 动作、2D 塔防、3D 探索、常规脚本和算法题五个模板。图集生成工具适合用常规脚本。把生成的素材复制到游戏的 `assets/`，点「资产预览」并刷新。PNG、SVG 可以查看图片，音频可试听。CSV 和 XLSX 预览最多显示 100 行、24 列，每格最多 256 个字符，XLSX 只显示首张工作表。检查全部记录时用第 21、22 课的程序。

游戏调试时，在工具栏打开闪电形「热重载」，按 `F11`，修改后按 `Ctrl+S`。编译失败时先看控制台，旧代码仍可能继续运行。显式窗口循环会重新进入 `main`，需要保留的进度请显式存档。发布时用「打包游戏」选桌面 EXE 或网页 ZIP，网页预设会附带画布与音频运行环境。

| 当前任务 | 快捷键 | 用途 |
| --- | --- | --- |
| 整理缩进 | `Ctrl+Shift+F` | 调用内置格式化 |
| 切换文件 | `Ctrl+O` | 打开已有源码 |
| 查看上次原生产物 | `F10` | 可复用当前会话最近一次成功构建 |
| 确认运行最新修改 | `F11` | 按所选模式重新检查、构建或运行 |
| 腾出编辑空间 | `Ctrl+B`、`Ctrl+J` | 切换侧边栏、底部面板 |

### 遇到问题先检查这些地方

| 现象 | 最先做的一步 |
| --- | --- |
| 终端版本和 Studio 不同 | 对照 `velo --version` 与 Studio 内置 `resources/tools/velo.exe` 的版本 |
| 看到缩进错误 | 显示空白字符，检查第一处错误上方的冒号，以及同层代码是否使用四个半角空格 |
| 读文件总是找不到 | 确认运行进程的工作目录，可通过 `std.os.cwd` 查看 |
| CSV 看上去正常却转不成结构体 | 核对表头大小写、空白和每个字段的类型，再用 `try_get` 查看原始文本 |
| HTTP 演示等待不返回 | 核对回环通信、请求总数、`serve_once` 调用次数以及 `join` 顺序 |
| 存档读出了另一个工程的记录 | 用 `SaveFile.path` 核对位置，按工程分开目录和槽名 |

## 继续学习与复验

[语言规范](SPEC_V5_LTS.md) · [游戏开发手册](GAME_DEV_MASTERCLASS_V5.md) · [Studio 安装与快捷键](../apps/velo-studio/README.md) · [标准库索引](../stdlib/README.md) · [图像、表格与归档](../stdlib/FILES.md) · [网络、存档、数值与 AI](../stdlib/TOOLS.md)

文档作者可在仓库根目录用 PowerShell 7.3 或更高版本运行 `./tools/verify_all_docs.ps1`。本教程的 34 个 Velo 代码块都附有期望输出，读键盘的例子还附有测试输入。更改示例后，同时检查运行结果、输出文件和解释文字。
