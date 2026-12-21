# 运行时等待环回归

这两项驱动使用 Rust 线程屏障精准重建调度顺序。原实现均在五秒看门狗处失败。可在仓库根目录运行[完整回归代码](../../../crates/velo-rt/src/scheduler/tests.rs)。

| 测试名 | 重现顺序 | 正确结果 |
| --- | --- | --- |
| `joining_a_cycle_across_workers_reports_an_error` | 两个工作线程各取到对方任务的句柄，同步后各等待对方结果。 | 有且仅有一个调用得到 `ErrorKind::Task`，另一个读到 42，两线程停止。 |
| `reverse_lock_order_rejects_the_wait_cycle` | 两线程先分别持有 A、B 互斥量，在屏障处同步，再各自获取另一把锁。 | 有且仅有一个调用得到 `ErrorKind::Invalid`，另一个完成并释放锁。 |

```powershell
cargo test --locked -p velo-rt --lib -- joining_a_cycle reverse_lock_order
cargo test --locked -p velo-rt --test audit -- --nocapture
cargo test --locked -p velo-db --test queries concurrent_revisions_keep_ast_and_type_identity
```

[审计负对照与压力驱动](../../../crates/velo-rt/tests/audit.rs) 另开独立子进程，验证已释放地址再次释放、驻留键仍有外部持有者、跨线程转移 ARC 句柄三种情况。后两组并发压力分别检查 8192 条消息和 12288 次共享输入修订。

## VeloPlay 10 万帧浸泡

用本次构建的 CLI 运行[测试程序](frames.vl)。无头模式中的帧率参数用于缩短人工等待时间，不测 FPS。每帧调用 `next_frame`、清屏、圆形绘制、字符串数组索引、更新标题和 `present`。要求帧数等于 100000，进程成功退出且 ARC 审计的 `live`、`double_free`、`invalid` 全部为零。此结果不覆盖 GPU 显存和驱动层分配。

```powershell
$env:VELO_AUDIT_MEM = '1'
$env:VELOPLAY_HEADLESS = '1'
$env:VELOPLAY_AUDIO = 'silent'
.\target\release\velo.exe run fuzz/regressions/mem/frames.vl
```
