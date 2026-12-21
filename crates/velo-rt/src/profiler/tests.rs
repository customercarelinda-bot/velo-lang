use super::*;

#[test]
fn path_identity_includes_callers_and_recursion() {
    let mut tree = Tree::default();
    for stack in [&[0, 1, 1][..], &[0, 1, 1], &[0, 2, 1], &[0, 1]] {
        tree.observe(stack);
    }
    let nodes = tree.finish();
    assert_eq!(nodes.len(), 5);
    assert_eq!(nodes[0].inclusive, 4);
    assert_eq!((nodes[1].own, nodes[1].inclusive), (1, 3));
    assert_eq!(
        (nodes[2].function, nodes[2].parent, nodes[2].own),
        (1, Some(1), 2)
    );
    assert_eq!(
        (nodes[4].function, nodes[4].parent, nodes[4].own),
        (1, Some(3), 1)
    );
}

#[test]
fn sampling_keeps_only_real_observations_when_present() {
    let mut worker = Worker::new(Mode::Sample, Instant::now());
    worker.enter(0);
    worker.enter(1);
    worker.exit();
    worker.enter(2);
    worker.observe();
    worker.observe();
    worker.exit();
    worker.exit();
    worker.observe();
    let report = worker.finish().unwrap();
    assert!(!report.short_sample);
    assert_eq!(report.nodes.len(), 2);
    assert_eq!((report.nodes[1].function, report.nodes[1].own), (2, 2));
}

#[test]
fn short_invocations_have_a_labelled_exit_snapshot() {
    let mut worker = Worker::new(Mode::Sample, Instant::now());
    worker.enter(0);
    worker.enter(1);
    worker.exit();
    worker.exit();
    let report = worker.finish().unwrap();
    assert!(report.short_sample);
    assert_eq!(report.nodes[1].own, 1);
}

#[test]
fn ffi_probes_cover_workers_cleanup_and_reused_threads() {
    let session = Session::start(Mode::Instrument).unwrap();
    assert!(Session::start(Mode::Sample).is_err());
    velo_profiler_enter(0);
    for _ in 0..3 {
        velo_profiler_enter(1);
        velo_profiler_exit();
    }
    thread::spawn(|| {
        velo_profiler_enter(2);
        velo_profiler_exit();
    })
    .join()
    .unwrap();
    velo_profiler_exit();
    let report = session.finish().unwrap();
    assert_eq!(report.threads.len(), 2);
    let nodes = &report.threads[0].nodes;
    assert_eq!(nodes[1].count, 3);
    assert_eq!(nodes[0].inclusive, nodes[0].own + nodes[1].own);
    assert_eq!(
        report.threads[0].active.as_nanos(),
        u128::from(nodes[0].inclusive)
    );
    assert_eq!(report.threads[1].nodes[0].function, 2);

    let cancelled = Session::start(Mode::Sample).unwrap();
    velo_profiler_enter(8);
    drop(cancelled);
    velo_profiler_exit();
    let invalid = Session::start(Mode::Instrument).unwrap();
    velo_profiler_exit();
    assert!(invalid.finish().is_err());

    let sample = Session::start(Mode::Sample).unwrap();
    velo_profiler_enter(4);
    // Wait for the actual timer, not for an assumed scheduling latency.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let slot = lock(&sample.registry.workers)[0].clone();
        if !lock(&slot).as_ref().unwrap().tree.nodes.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "profiler timer did not tick");
        thread::sleep(INTERVAL);
    }
    velo_profiler_exit();
    let report = sample.finish().unwrap();
    assert!(!report.threads[0].short_sample);
    assert_eq!(report.threads[0].nodes[0].function, 4);
}
