use super::*;
use crate::{enter_frame, record_error, take_error, velo_arc_release};
use std::collections::HashSet;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Barrier, mpsc::channel};

#[test]
fn invalid_pool_sizes_fail_before_starting_workers() {
    assert!(matches!(VeloPool::new(0), Err(e) if e.kind==ErrorKind::Invalid));
    assert!(matches!(VeloPool::new(usize::MAX), Err(e) if e.kind==ErrorKind::Allocation));
}

#[test]
fn a_pending_timer_leaves_the_only_worker_available() {
    let pool = Arc::new(VeloPool::new(1).unwrap());
    let nested = pool.clone();
    let outer = pool
        .spawn(move || {
            let (tx, rx) = channel();
            let _job = nested.spawn(move || {
                tx.send(42).unwrap();
                Ok(())
            })?;
            // This cannot succeed by sleeping: the only worker is in this frame.
            nested.delay(Duration::from_millis(20))?;
            Ok(rx.try_recv().unwrap())
        })
        .unwrap();
    assert_eq!(outer.join().unwrap(), 42);
    pool.drain().unwrap();
}

#[test]
fn independent_workers_reach_the_same_barrier() {
    let pool = VeloPool::new(4).unwrap();
    let barrier = Arc::new(Barrier::new(4));
    let tasks: Vec<_> = (0..4)
        .map(|_| {
            let barrier = barrier.clone();
            pool.spawn(move || {
                barrier.wait();
                Ok(thread::current().id())
            })
            .unwrap()
        })
        .collect();
    let workers: HashSet<_> = tasks.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(workers.len(), 4);
    assert!(!workers.contains(&thread::current().id()));
}

#[test]
fn detached_tasks_drain_and_release_all_captures() {
    let pool = VeloPool::new(3).unwrap();
    let total = Arc::new(AtomicUsize::new(0));
    for _ in 0..512 {
        let total = total.clone();
        drop(
            pool.spawn(move || {
                total.fetch_add(1, SeqCst);
                Ok(total)
            })
            .unwrap(),
        );
    }
    pool.drain().unwrap();
    assert_eq!(total.load(SeqCst), 512);
    assert_eq!(Arc::strong_count(&total), 1);
    assert_eq!(pool.spawn(|| Ok(42)).unwrap().join().unwrap(), 42);
}

#[test]
fn pool_drop_finishes_queued_jobs_and_results_can_outlive_pool() {
    let count = Arc::new(AtomicUsize::new(0));
    let task = {
        let pool = VeloPool::new(1).unwrap();
        for _ in 0..30 {
            let count = count.clone();
            drop(pool.spawn(move || Ok(count.fetch_add(1, SeqCst))).unwrap());
        }
        pool.spawn(|| Ok("ready")).unwrap()
    };
    assert_eq!(count.load(SeqCst), 30);
    assert_eq!(task.join().unwrap(), "ready");
}

#[test]
fn nested_join_executes_the_specific_dependency_even_with_one_worker() {
    let pool = Arc::new(VeloPool::new(1).unwrap());
    let inner = pool.clone();
    let task = pool
        .spawn(move || {
            let (tx, rx) = channel();
            let earlier = inner.spawn(move || Ok(rx.recv().unwrap()))?;
            let required = inner.spawn(move || {
                tx.send(10).unwrap();
                Ok(32)
            })?;
            Ok(required.join()? + earlier.join()?)
        })
        .unwrap();
    assert_eq!(task.join().unwrap(), 42);
    pool.drain().unwrap();
}

#[test]
fn worker_rejects_self_drain_and_self_shutdown() {
    let pool = Arc::new(VeloPool::new(1).unwrap());
    let inner = pool.clone();
    pool.spawn(move || {
        assert_eq!(inner.drain().unwrap_err().kind, ErrorKind::Task);
        assert_eq!(inner.shutdown().unwrap_err().kind, ErrorKind::Task);
        Ok(())
    })
    .unwrap()
    .join()
    .unwrap();
    pool.spawn(|| Ok(())).unwrap().join().unwrap();
}

#[test]
fn reverse_lock_order_rejects_the_wait_cycle() {
    let a = Arc::new(VeloMutex::new(1));
    let b = Arc::new(VeloMutex::new(2));
    let ready = Arc::new(Barrier::new(2));
    let (tx, rx) = channel();
    let mut threads = vec![];
    for (outer, inner) in [(a.clone(), b.clone()), (b, a)] {
        let ready = ready.clone();
        let tx = tx.clone();
        threads.push(thread::spawn(move || {
            let nested = outer
                .with(|_| {
                    ready.wait();
                    inner.with(|_| ())
                })
                .unwrap();
            tx.send(nested).unwrap();
        }));
    }
    let mut rejected = 0;
    for _ in 0..2 {
        if let Err(error) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("mutex deadlock")
        {
            assert_eq!(error.kind, ErrorKind::Invalid);
            assert!(error.message.contains("cyclic"));
            rejected += 1;
        }
    }
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(rejected, 1);
}

#[test]
fn joining_a_cycle_across_workers_reports_an_error() {
    let pool = VeloPool::new(2).unwrap();
    let both = Arc::new(Barrier::new(2));
    let (done, progress) = channel();
    let job = || {
        let (tx, rx) = channel::<Arc<VeloTask<i64>>>();
        let both = both.clone();
        let done = done.clone();
        let task = pool
            .spawn(move || {
                let other = rx.recv().unwrap();
                both.wait();
                let result = other.take_result();
                done.send(result).unwrap();
                Ok(42)
            })
            .unwrap();
        (tx, Arc::new(task))
    };
    let (ta, a) = job();
    let (tb, b) = job();
    ta.send(b).unwrap();
    tb.send(a).unwrap();
    let mut rejected = 0;
    for _ in 0..2 {
        match progress.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(value)) => assert_eq!(value, 42),
            Ok(Err(error)) => {
                assert_eq!(error.kind, ErrorKind::Task);
                assert!(error.message.contains("cyclic"));
                rejected += 1;
            }
            Err(_) => {
                // A failed pool would block Drop on both stuck workers.
                std::mem::forget(pool);
                panic!("workers deadlocked waiting for each other");
            }
        }
    }
    assert_eq!(rejected, 1);
    pool.shutdown().unwrap();
}

#[test]
fn waiting_for_self_fails_without_consuming_the_result() {
    let pool = VeloPool::new(1).unwrap();
    let (tx, rx) = channel::<Arc<VeloTask<i64>>>();
    let t = Arc::new(
        pool.spawn(move || {
            let same = rx.recv().unwrap();
            assert_eq!(same.take_result().unwrap_err().kind, ErrorKind::Task);
            Ok(7)
        })
        .unwrap(),
    );
    tx.send(t.clone()).unwrap();
    assert_eq!(t.take_result().unwrap(), 7);
}

#[test]
fn handle_allocation_failure_never_schedules_the_callback() {
    let pool = VeloPool::new(1).unwrap();
    let runs = Arc::new(AtomicUsize::new(0));
    let captured = runs.clone();
    let rejected: Outcome<()> = pool.submit(
        move || Ok(captured.fetch_add(1, SeqCst)),
        |_| {
            Err(RtError::new(
                ErrorKind::Allocation,
                "test allocation failure",
            ))
        },
    );
    assert_eq!(rejected.unwrap_err().kind, ErrorKind::Allocation);
    pool.drain().unwrap();
    assert_eq!(runs.load(SeqCst), 0);
    assert_eq!(Arc::strong_count(&runs), 1);
}

#[test]
fn dropping_the_last_pool_owner_inside_a_job_does_not_join_itself() {
    let pool = Arc::new(VeloPool::new(1).unwrap());
    let weak = Arc::downgrade(&pool);
    let inner = pool.clone();
    let (tx, rx) = channel();
    let task = pool
        .spawn(move || {
            rx.recv().unwrap();
            drop(inner);
            Ok(())
        })
        .unwrap();
    let second = pool.spawn(|| Ok(42)).unwrap();
    drop(pool);
    tx.send(()).unwrap();
    task.join().unwrap();
    assert!(weak.upgrade().is_none());
    assert_eq!(second.join().unwrap(), 42);
}

#[test]
fn shutdown_is_idempotent_and_rejects_further_submissions() {
    let pool = VeloPool::new(2).unwrap();
    let task = pool.spawn(|| Ok(7)).unwrap();
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| pool.shutdown().unwrap());
        }
    });
    assert_eq!(task.join().unwrap(), 7);
    assert!(matches!(pool.spawn(||Ok(0)),Err(e) if e.kind==ErrorKind::Closed));
    pool.shutdown().unwrap();
}

#[test]
fn worker_survives_rust_panic_with_submitter_trace() {
    let pool = VeloPool::new(1).unwrap();
    let failed = {
        let _guard = enter_frame("caller", "main.vl", 12, 4);
        pool.spawn(|| -> Outcome<()> { panic!("worker failed") })
            .unwrap()
    };
    let failure = failed.join().unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Panic);
    assert!(failure.to_string().contains("main.vl:12:4"));
    assert_eq!(pool.spawn(|| Ok(42)).unwrap().join().unwrap(), 42);
}

#[test]
fn worker_and_parent_diagnostics_stay_isolated_during_nested_join() {
    let pool = Arc::new(VeloPool::new(1).unwrap());
    let inner = pool.clone();
    let _parent = enter_frame("main", "main.vl", 1, 1);
    record_error(RtError::new(ErrorKind::Invalid, "parent"));
    let error = pool
        .spawn(move || {
            let _outer = enter_frame("outer", "jobs.vl", 3, 7);
            record_error(RtError::new(ErrorKind::Invalid, "outer"));
            let failure = inner
                .spawn(|| -> Outcome<()> {
                    assert!(take_error().is_none());
                    let _leaf = enter_frame("leaf", "jobs.vl", 5, 2);
                    Err(RtError::new(ErrorKind::Bounds, "task failed"))
                })?
                .join()
                .unwrap_err();
            assert_eq!(take_error().unwrap().message, "outer");
            Ok(failure)
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(error.kind, ErrorKind::Bounds);
    let names: Vec<_> = error.frames.iter().map(|f| f.function.as_str()).collect();
    assert_eq!(names, ["main", "outer", "leaf"]);
    assert_eq!(take_error().unwrap().message, "parent");
}

#[test]
fn channel_drains_fifo_before_reporting_end() {
    let ch = VeloChannel::new(0);
    for value in 0..1024 {
        ch.send(value).unwrap();
    }
    ch.close();
    ch.close();
    assert_eq!(ch.send(-1).unwrap_err().kind, ErrorKind::Closed);
    for value in 0..1024 {
        assert_eq!(ch.recv(), Some(value));
    }
    assert_eq!(ch.recv(), None);
}

#[test]
fn close_wakes_senders_and_receivers() {
    let full = VeloChannel::new(1);
    let empty = VeloChannel::<usize>::new(2);
    full.send(8).unwrap();
    let ready = Barrier::new(9);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                ready.wait();
                assert_eq!(full.send(9).unwrap_err().kind, ErrorKind::Closed);
            });
            scope.spawn(|| {
                ready.wait();
                assert_eq!(empty.recv(), None);
            });
        }
        ready.wait();
        full.close();
        empty.close();
    });
    assert_eq!(full.recv(), Some(8));
}

#[test]
fn bounded_channel_stress_has_no_lost_or_duplicate_values() {
    let ch = VeloChannel::new(7);
    thread::scope(|scope| {
        let readers: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| std::iter::from_fn(|| ch.recv()).collect::<Vec<_>>()))
            .collect();
        let writers: Vec<_> = (0..4)
            .map(|producer| {
                let channel = &ch;
                scope.spawn(move || {
                    for n in 0..512 {
                        channel.send(producer * 512 + n).unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        ch.close();
        let mut data: Vec<_> = readers
            .into_iter()
            .flat_map(|reader| reader.join().unwrap())
            .collect();
        data.sort_unstable();
        assert_eq!(data, (0..2048).collect::<Vec<_>>());
    });
}

#[test]
fn channel_drop_releases_unread_and_rejected_messages() {
    let item = Arc::new("message");
    let ch = VeloChannel::new(0);
    for _ in 0..10 {
        ch.send(item.clone()).unwrap();
    }
    ch.close();
    assert!(ch.send(item.clone()).is_err());
    assert_eq!(Arc::strong_count(&item), 11);
    drop(ch);
    assert_eq!(Arc::strong_count(&item), 1);
}

#[test]
fn mutex_serializes_updates_and_rejects_reentrant_access() {
    let value = VeloMutex::new(0);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..1000 {
                    value.with(|n| *n += 1).unwrap();
                }
            });
        }
    });
    assert_eq!(
        value
            .with(|n| {
                assert_eq!(value.with(|_| ()).unwrap_err().kind, ErrorKind::Invalid);
                *n
            })
            .unwrap(),
        4000
    );
}

#[test]
fn rust_panic_poisons_the_mutex() {
    let value = VeloMutex::new(1);
    let _ = catch_unwind(|| value.with(|_| panic!("mutator failed")));
    assert_eq!(value.with(|n| *n).unwrap_err().kind, ErrorKind::Poisoned);
}

unsafe extern "C" fn double(value: i64, out: *mut i64) -> i32 {
    unsafe { out.write(value.wrapping_mul(2)) };
    0
}
unsafe extern "C" fn fail(_: i64, _: *mut i64) -> i32 {
    let _worker = enter_frame("work", "jobs.vl", 4, 9);
    let err = RtError::new(ErrorKind::Overflow, "failure in callback");
    record_error(err);
    ErrorKind::Overflow.code()
}
unsafe extern "C" fn add(value: *mut i64, delta: i64) -> i32 {
    unsafe { *value = (*value).wrapping_add(delta) };
    0
}
unsafe extern "C" fn reject_change(value: *mut i64, _: i64) -> i32 {
    unsafe { *value = 0 };
    -1
}

#[test]
fn abi_rejects_null_arguments_without_consuming_task() {
    unsafe {
        assert!(velo_pool_new(0).is_null());
        assert!(velo_spawn(null(), Some(double), 0).is_null());
        let pool = velo_pool_new(1);
        assert!(velo_spawn(pool, None, 21).is_null());
        let task = velo_spawn(pool, Some(double), 21);
        assert_eq!(velo_task_join(task, null_mut()), ErrorKind::Invalid.code());
        let mut out = 0;
        assert_eq!(velo_task_join(task, &mut out), 0);
        assert_eq!(out, 42);
        assert_eq!(velo_task_join(task, &mut out), ErrorKind::Task.code());
        assert_eq!(velo_pool_drain(pool), 0);
        assert_eq!(velo_pool_shutdown(pool), 0);
        assert!(velo_spawn(pool, Some(double), 0).is_null());
        assert_eq!(velo_arc_release(task.cast()), 0);
        assert_eq!(velo_arc_release(pool.cast()), 0);
    }
}

#[test]
fn abi_join_transfers_error_and_source_frames() {
    let _caller = enter_frame("call", "main.vl", 12, 1);
    unsafe {
        let pool = velo_pool_new(1);
        let task = velo_spawn(pool, Some(fail), 0);
        let mut out = 21;
        assert_eq!(velo_task_join(task, &mut out), ErrorKind::Overflow.code());
        assert_eq!(out, 21);
        let err = take_error().unwrap();
        assert_eq!(err.frames.len(), 2);
        assert_eq!(err.frames[0].function, "call");
        assert_eq!(err.frames[1].function, "work");
        assert_eq!(velo_arc_release(task.cast()), 0);
        assert_eq!(velo_arc_release(pool.cast()), 0);
    }
}

#[test]
fn abi_channel_does_not_consume_message_on_invalid_output() {
    unsafe {
        let ch = velo_channel_new(1);
        assert_eq!(velo_channel_send(ch, -33), 0);
        assert_eq!(velo_channel_recv(ch, null_mut()), ErrorKind::Invalid.code());
        assert_eq!(velo_channel_close(ch), 0);
        let mut out = 0;
        assert_eq!(velo_channel_recv(ch, &mut out), 0);
        assert_eq!(out, -33);
        assert_eq!(velo_channel_recv(ch, &mut out), 1);
        assert_eq!(out, -33);
        assert_eq!(velo_channel_send(ch, 0), ErrorKind::Closed.code());
        assert_eq!(velo_arc_release(ch.cast()), 0);
    }
}

#[test]
fn abi_mutex_rolls_back_failed_callback_and_isolates_stale_errors() {
    unsafe {
        let mutex = velo_mutex_new(10);
        assert_eq!(velo_mutex_with(mutex, None, 0), ErrorKind::Invalid.code());
        assert_eq!(velo_mutex_with(mutex, Some(add), 7), 0);
        assert_eq!(
            velo_mutex_with(mutex, Some(reject_change), 0),
            ErrorKind::Task.code()
        );
        let mut out = 0;
        assert_eq!(velo_mutex_load(mutex, &mut out), 0);
        assert_eq!(out, 17);
        assert_eq!(velo_arc_release(mutex.cast()), 0);
    }
}
