use super::concurrency as jobs;
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn strong(value: i64) -> usize {
    // SAFETY: Every caller retains a live owner throughout the assertion.
    unsafe { crate::velo_arc_strong_count(value as *mut u8) }
}
#[test]
fn channel_transfers_ownership_and_rejects_closed_sends() {
    let channel = jobs::channel(2).unwrap();
    let label = string("item").unwrap();
    assert_eq!(jobs::send(channel, label, 5).unwrap(), 1);
    assert_eq!(strong(label), 2);
    jobs::close(channel).unwrap();
    assert_eq!(jobs::send(channel, label, 5).unwrap(), 0);
    assert_eq!(strong(label), 2);
    let present = jobs::recv(channel).unwrap();
    assert_eq!(strong(label), 2);
    release(present);
    assert_eq!(strong(label), 1);
    release(jobs::recv(channel).unwrap());
    release(channel);
    release(label);
    assert!(jobs::channel(-1).is_err());
}

fn environment(code: usize) -> i64 {
    // SAFETY: 8 bytes for the function pointer, no managed fields.
    unsafe {
        let p = crate::velo_record_new(8, std::ptr::null(), 0);
        assert!(!p.is_null());
        p.add(16).cast::<usize>().write(code);
        p as i64
    }
}
unsafe extern "C" fn plus_one(_env: i64, n: i64) -> i64 {
    n + 1
}
#[test]
fn mutex_swap_and_update_balance_ownership() {
    let initial = string("initial").unwrap();
    let next = string("next").unwrap();
    let handle = jobs::mutex(initial, 5).unwrap();
    assert_eq!(strong(initial), 2);
    let old = jobs::swap(handle, next).unwrap();
    assert_eq!(old, initial);
    assert_eq!(strong(next), 2);
    release(old);
    assert_eq!(strong(initial), 1);
    let copy = jobs::read(handle).unwrap();
    assert_eq!(strong(next), 3);
    release(copy);
    release(handle);
    assert_eq!(strong(next), 1);
    release(initial);
    release(next);
    let counter = jobs::mutex(41, 0).unwrap();
    let closure = environment(plus_one as *const () as usize);
    assert_eq!(jobs::update(counter, closure).unwrap(), 42);
    assert_eq!(jobs::read(counter).unwrap(), 42);
    release(counter);
    release(closure);
}
static COMPLETED: AtomicUsize = AtomicUsize::new(0);

#[test]
fn task_delays_validate_abi_milliseconds() {
    assert!(jobs::task_sleep(-1).is_err());
    assert_eq!(jobs::task_sleep(0).unwrap(), 0);
}

unsafe extern "C" fn job(_env: i64) -> i64 {
    COMPLETED.fetch_add(1, Ordering::Relaxed);
    21
}
#[test]
fn job_results_are_consumed_once_and_detached_jobs_drain() {
    let closure = environment(job as *const () as usize);
    let task = jobs::spawn(closure, 0).unwrap();
    assert_eq!(jobs::join(task).unwrap(), 21);
    assert!(jobs::join(task).is_err());
    release(task);
    for _ in 0..100 {
        release(jobs::spawn(closure, 0).unwrap());
    }
    jobs::drain().unwrap();
    assert_eq!(COMPLETED.load(Ordering::Relaxed), 101);
    assert_eq!(strong(closure), 1);
    release(closure);
    jobs::drain().unwrap();
}

unsafe extern "C" fn echo_environment(env: i64) -> i64 {
    retain(env)
}
#[test]
fn dropping_unjoined_managed_task_releases_value() {
    let env = environment(echo_environment as *const () as usize);
    release(jobs::spawn(env, 6).unwrap());
    let handle = jobs::spawn(env, 6).unwrap();
    let result = jobs::join(handle).unwrap();
    assert_eq!(result, env);
    release(handle);
    jobs::drain().unwrap();
    assert_eq!(strong(env), 2);
    release(result);
    release(env);
}

#[test]
fn loopback_tcp_binary_and_invalid_port() {
    assert!(port_number(-1).is_err());
    assert!(port_number(65536).is_err());
    assert!(connect("127.0.0.1", 0).is_err());
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let client = connect("127.0.0.1", listener.local_addr().unwrap().port()).unwrap();
    let server = socket(listener.accept().unwrap().0).unwrap();
    assert_eq!(send_tcp(&client, &[0, 255, 8]).unwrap(), 3);
    assert_eq!(read_tcp(&server, 3, true).unwrap(), vec![0, 255, 8]);
    assert!(read_tcp(&server, -1, false).is_err());
    assert!(read_tcp(&server, MAX_BODY as i64 + 1, true).is_err());
}

#[test]
fn utf8_http_get_and_post_on_ephemeral_port() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("http://{}/echo", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for method in ["GET", "POST"] {
            let stream = socket(listener.accept().unwrap().0).unwrap();
            let args = http::read_request(&stream).unwrap();
            assert_eq!(args[0], method);
            assert_eq!(args[1], "/echo");
            http::reply(&stream, 200, &format!("你好{}", args[2]), false).unwrap();
        }
    });
    assert_eq!(
        http::request("GET", &address, "").unwrap(),
        (200, "你好".to_owned())
    );
    assert_eq!(
        http::request("POST", &address, "世界").unwrap(),
        (200, "你好世界".to_owned())
    );
    server.join().unwrap();
}
