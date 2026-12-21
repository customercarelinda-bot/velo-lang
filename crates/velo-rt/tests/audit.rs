//! Each child owns its process registry. Never change the environment of a
//! multi-threaded test process or turn the detector off for a failing case.
use std::{
    process::{Command, Stdio},
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};
use velo_rt::*;

const TASKS: usize = 8192;

fn stress() {
    let pool = Arc::new(VeloPool::new(8).unwrap());
    let queue = Arc::new(VeloChannel::new(7));
    let seen = Arc::new(VeloMutex::new(vec![false; TASKS]));
    let start = Arc::new(Barrier::new(8));
    thread::scope(|scope| {
        for _ in 0..4 {
            let queue = queue.clone();
            let seen = seen.clone();
            let start = start.clone();
            scope.spawn(move || {
                start.wait();
                while let Some(msg) = queue.recv() {
                    let ptr = msg as *mut u8;
                    // SAFETY: the sender transferred ownership of a fully
                    // initialized word through the synchronized queue.
                    let id = unsafe { ptr.cast::<usize>().read() };
                    seen.with(|flags| {
                        assert!(!flags[id]);
                        flags[id] = true;
                    })
                    .unwrap();
                    assert_eq!(unsafe { velo_arc_release(ptr) }, 0);
                }
            });
        }
        let mut senders = vec![];
        for lane in 0..4 {
            let queue = queue.clone();
            let pool = pool.clone();
            let start = start.clone();
            senders.push(scope.spawn(move || {
                start.wait();
                let mut handles = vec![];
                for i in (lane..TASKS).step_by(4) {
                    let queue = queue.clone();
                    handles.push(
                        pool.spawn(move || {
                            let p = unsafe {
                                velo_arc_alloc(size_of::<usize>(), align_of::<usize>(), None)
                            };
                            assert!(!p.is_null());
                            // SAFETY: this worker is the initial and sole owner.
                            unsafe {
                                p.cast::<usize>().write(i);
                                assert_eq!(velo_arc_retain(p), 0);
                                queue.send(p as usize)?;
                                assert_eq!(velo_arc_release(p), 0);
                            }
                            Ok(i)
                        })
                        .unwrap(),
                    );
                }
                for (i, handle) in handles.into_iter().enumerate() {
                    assert_eq!(handle.join().unwrap(), i * 4 + lane);
                }
            }));
        }
        for sender in senders {
            sender.join().unwrap();
        }
        pool.drain().unwrap();
        queue.close();
    });
    pool.shutdown().unwrap();
    assert!(seen.with(|flags| flags.iter().all(|x| *x)).unwrap());
    assert_eq!(velo_audit_finish(), 0);
}

fn child(case: &str) {
    assert_eq!(std::env::var("VELO_AUDIT_MEM").unwrap(), "1");
    match case {
        "stress" => stress(),
        "intern" => unsafe {
            // Releasing the cache must not disguise a real outstanding owner.
            let handle = velo_str_intern(b"running".as_ptr(), 7);
            assert!(!handle.is_null());
            assert_eq!(velo_arc_retain(handle.cast()), 0);
            assert_ne!(velo_audit_finish(), 0);
            assert_eq!(velo_arc_release(handle.cast()), 0);
            assert_eq!(velo_arc_release(handle.cast()), 0);
            assert_eq!(velo_audit_finish(), 0);
        },
        "double" => unsafe {
            // An audited second release with no intervening reallocation must
            // fail in the registry before accessing the obsolete allocation.
            let p = velo_arc_alloc(1, 1, None);
            assert!(!p.is_null());
            p.write(1);
            assert_eq!(velo_arc_release(p), 0);
            assert_ne!(velo_arc_release(p), 0);
            assert!(take_error().unwrap().message.contains("double release"));
            assert_ne!(velo_audit_finish(), 0);
        },
        _ => unreachable!(),
    }
}

#[test]
fn isolated_memory_audit() {
    if let Ok(case) = std::env::var("VELO_AUDIT_TEST_CHILD") {
        return child(&case);
    }
    for (case, expected) in [
        ("double", "live=0 double_free=1 invalid=0"),
        ("intern", "live=1 double_free=0 invalid=0 strong=2"),
        ("stress", "allocated=8192 freed=8192"),
    ] {
        let mut job = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "isolated_memory_audit", "--nocapture"])
            .env("VELO_AUDIT_MEM", "1")
            .env("VELO_AUDIT_TEST_CHILD", case)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while job.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                let _ = job.kill();
                let _ = job.wait();
                panic!("{case} audit child timed out");
            }
            thread::sleep(Duration::from_millis(20));
        }
        let result = job.wait_with_output().unwrap();
        let log = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success() && log.contains(expected),
            "{case}: {log}"
        );
        if case != "double" {
            assert!(
                log.contains("live=0 double_free=0 invalid=0 strong=0"),
                "{log}"
            );
        }
        eprint!("{case} {log}");
    }
}
