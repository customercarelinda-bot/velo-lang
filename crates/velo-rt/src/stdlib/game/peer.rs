//! Winit uses one event loop per process. A local peer runs the same
//! executable (including the original JIT arguments) with a loopback port.
//! No shell or executable path is accepted from the game or network.
use super::*;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
const PORT: &str = "VELOPLAY_LOCAL_PEER_PORT";
fn port() -> u16 {
    std::env::var(PORT)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}
pub(super) fn reap() {
    if let Ok(mut child) = CHILD.try_lock() {
        if child
            .as_mut()
            .and_then(|c| c.try_wait().ok().flatten())
            .is_some()
        {
            *child = None;
        }
    }
}
std_exports! {
    fn velo_game_local_peer_port(){ Ok(port().into()) }
    fn velo_game_launch_peer(number){
        if port()!=0 || !(1..=65535).contains(&number){return Ok(0)}
        reap();
        let mut child=CHILD.lock().map_err(|_|invalid("local peer lock"))?;
        if child.is_some(){return Ok(0)}
        let exe=std::env::current_exe().map_err(|e|invalid(e.to_string()))?;
        let mut cmd=Command::new(exe);
        cmd.args(std::env::args_os().skip(1)).env(PORT,number.to_string()).stdin(Stdio::null());
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        *child=cmd.spawn().ok();
        Ok(i64::from(child.is_some()))
    }
    fn velo_game_place_peer(right){
        session(|s|{s.window().map_err(invalid)?.place_peer(right!=0);Ok(0)})
    }
}
