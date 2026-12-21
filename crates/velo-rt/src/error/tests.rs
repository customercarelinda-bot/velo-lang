use super::*;
use std::ptr;

#[test]
fn error_retains_original_vl_locations_after_cleanup() {
    let _a = enter_frame("main", "入口.vl", 3, 2);
    {
        let _b = enter_frame("read", "io.vl", 8, 6);
        assert_eq!(velo_frame_location(11, 7), 0);
        let text = "无效的索引";
        let code = unsafe { velo_error_set(-2, text.as_ptr(), text.len()) };
        assert_eq!(code, ErrorKind::Bounds.code());
    }
    assert_eq!(velo_error_code(), -2);
    let error = take_error().unwrap();
    assert_eq!(error.frames.len(), 2);
    assert_eq!(
        error.to_string(),
        "Velo Bounds (-2): 无效的索引\n    at read (io.vl:11:7)\n    at main (入口.vl:3:2)"
    );
    assert_eq!(velo_error_code(), 0);
}

#[test]
fn abi_trace_and_message_use_two_pass_copy_with_no_partial_utf8() {
    let msg = "bad \0文本";
    unsafe {
        assert_eq!(
            velo_frame_push(b"run".as_ptr(), 3, b"a.vl".as_ptr(), 4, 10, 2),
            0
        );
        assert_eq!(velo_error_set(-1, msg.as_ptr(), msg.len()), -1);
        assert_eq!(velo_frame_pop(), 0);
        let mut buf = [0xcc; 24];
        assert_eq!(velo_error_message(buf.as_mut_ptr(), 4), msg.len());
        assert_eq!(buf, [0xcc; 24]);
        assert_eq!(velo_error_message(buf.as_mut_ptr(), buf.len()), msg.len());
        assert_eq!(&buf[..msg.len()], msg.as_bytes());
        let n = velo_error_trace(ptr::null_mut(), 0);
        let mut trace = vec![0; n];
        assert_eq!(velo_error_trace(trace.as_mut_ptr(), n), n);
        assert!(
            String::from_utf8(trace)
                .unwrap()
                .ends_with("at run (a.vl:10:2)")
        );
        velo_error_clear();
        assert_eq!(velo_error_message(ptr::null_mut(), 0), 0);
    }
}

#[test]
fn invalid_abi_inputs_fail_without_installing_frames() {
    unsafe {
        assert_eq!(velo_frame_push(ptr::null(), 1, ptr::null(), 0, 0, 0), -1);
        assert_eq!(
            velo_frame_push([0xff].as_ptr(), 1, ptr::null(), 0, 0, 0),
            -4
        );
        assert_eq!(velo_error_set(-100, ptr::null(), 0), -1);
    }
    assert_eq!(velo_frame_pop(), -1);
    assert_eq!(velo_frame_location(0, 0), -1);
    assert!(take_error().unwrap().frames.is_empty());
}

#[test]
fn task_errors_and_frames_do_not_overwrite_the_parent() {
    let _guard = enter_frame("schedule", "main.vl", 5, 10);
    record_error(RtError::new(ErrorKind::Io, "parent"));
    let child = task_context(|| {
        assert_eq!(velo_error_code(), 0);
        assert_eq!(velo_frame_pop(), -1);
        let _g = enter_frame("child", "task.vl", 1, 9);
        Err::<(), _>(RtError::new(ErrorKind::Task, "child"))
    });
    let err = child().unwrap_err();
    assert_eq!(err.frames.len(), 2);
    assert_eq!(take_error().unwrap().message, "parent");
    assert_eq!(frames().len(), 1);
}

#[test]
fn io_preserves_os_details() {
    let e = RtError::from(std::io::Error::from_raw_os_error(2));
    assert_eq!(e.kind, ErrorKind::Io);
    assert_eq!(e.os_code, Some(2));
}

#[test]
fn panic_reports_the_language_stack_in_a_child_process() {
    const CHILD: &str = "VELO_RUNTIME_PANIC_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let _main = enter_frame("main", "program.vl", 1, 2);
        let _calc = enter_frame("divide", "math.vl", 17, 8);
        let text = "division by zero";
        unsafe {
            velo_panic(text.as_ptr(), text.len());
        }
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "error::tests::panic_reports_the_language_stack_in_a_child_process",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(101), "{stderr}");
    assert!(
        stderr.contains("Velo Panic (-10): division by zero"),
        "{stderr}"
    );
    assert!(
        stderr.find("at divide (math.vl:17:8)").unwrap()
            < stderr.find("at main (program.vl:1:2)").unwrap()
    );
}
