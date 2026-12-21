//! 独立静态链接驱动。仅通过 ABI 访问目标文件和运行时静态库。
// 链接静态归档时，rustc 无法从中读取 wgpu、getrandom 的系统库元数据。
// 直接使用目标系统 SDK 的导入库，避免依赖构建机 Cargo 缓存中的 windows.*.lib。
#[cfg(target_os = "windows")]
#[link(name = "bcrypt")]
#[link(name = "advapi32")]
#[link(name = "ole32")]
#[link(name = "oleaut32")]
#[link(name = "propsys")]
#[link(name = "runtimeobject")]
#[link(name = "shell32")]
#[link(name = "gdi32")]
#[link(name = "imm32")]
#[link(name = "uxtheme")]
#[link(name = "dwmapi")]
#[link(name = "user32")]
unsafe extern "C" {}

#[cfg(target_os = "linux")]
#[link(name = "udev")]
#[link(name = "asound")]
unsafe extern "C" {}

#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
#[link(name = "CoreAudio", kind = "framework")]
#[link(name = "AudioToolbox", kind = "framework")]
#[link(name = "ApplicationServices", kind = "framework")]
#[link(name = "CoreVideo", kind = "framework")]
#[link(name = "Carbon", kind = "framework")]
#[link(name = "IOKit", kind = "framework")]
#[link(name = "objc")]
#[link(name = "CoreFoundation", kind = "framework")]
#[link(name = "CoreGraphics", kind = "framework")]
#[link(name = "Foundation", kind = "framework")]
#[link(name = "QuartzCore", kind = "framework")]
#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {}

unsafe extern "C" {
    fn velo_main();
    #[cfg(velo_game_bundle)]
    fn velo_game_reporter_init();
    // Explicit targets can use a compact sysroot with a distinct vector ABI.
    #[cfg_attr(not(velo_external_runtime), link_name = "velo_error_code_words_abi_v4")]
    fn velo_error_code() -> i32;
    fn velo_error_print() -> i32;
    #[cfg(not(velo_external_runtime))]
    fn velo_audit_finish() -> i32;
}

fn main() {
    // SAFETY: 链接的是 runtime 示例生成的同步入口和同版本 velo-rt。
    unsafe {
        #[cfg(velo_game_bundle)]
        velo_game_reporter_init();
        velo_main();
        #[cfg(not(velo_external_runtime))]
        let audit_failed = velo_audit_finish() != 0;
        if velo_error_code() != 0 {
            velo_error_print();
            std::process::exit(1);
        }
        #[cfg(not(velo_external_runtime))]
        if audit_failed {
            std::process::exit(1);
        }
    }
}
