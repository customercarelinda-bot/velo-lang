//! Build-time Windows PE template. Only the unlinked build helper writes a catalog.
//! The linker replaces the entry marker with the RVA of Cranelift's velo_main.
//! The installed compiler never launches the helper, and the final executable
//! needs neither the compiler nor a separate runtime to start.
#[cfg(not(all(windows, target_arch = "x86_64")))]
fn main() {
    panic!("Velo Studio's PE host requires x86_64 Windows");
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn main() -> std::io::Result<()> {
    use std::io::Write;

    unsafe extern "C" {
        static __ImageBase: u8;
    }
    // Volatile and writable in the template to prevent constant propagation.
    #[used]
    #[unsafe(link_section = ".vstart")]
    static mut START: u32 = u32::from_le_bytes(*b"VST4");

    let image = &raw const __ImageBase as usize;
    // SAFETY: START is properly aligned, initialized and never mutated in-process.
    let offset = unsafe { (&raw const START).read_volatile() };
    if offset != u32::from_le_bytes(*b"VST4") {
        // SAFETY: only the host-side linker sets this field. It resolves the
        // entry in the executable code section, never in data or a debug record.
        let start: unsafe extern "C" fn() = unsafe { std::mem::transmute(image + offset as usize) };
        // A Studio template serves both normal binaries and packaged games.
        // Only an embedded game version record enables the reporter.
        velo_rt::velo_game_reporter_init();
        unsafe { start() };
        let audit_failed = velo_rt::velo_audit_finish() != 0;
        if velo_rt::velo_error_code() != 0 {
            velo_rt::velo_error_print();
            std::process::exit(1);
        }
        if audit_failed {
            std::process::exit(1);
        }
        return Ok(());
    }

    let target = std::env::args_os().nth(1).expect("expected template file");
    let mut out = std::io::BufWriter::new(std::fs::File::create(target)?);
    writeln!(out, "Velo Studio PE x64, words ABI 4")?;
    for (name, address) in velo_rt::runtime_symbols() {
        let rva = u32::try_from(address as usize - image).expect("runtime symbol outside host");
        writeln!(out, "{rva} {name}")?;
    }
    writeln!(out)?;
    let mut host = std::fs::File::open(std::env::current_exe()?)?;
    std::io::copy(&mut host, &mut out)?;
    out.flush()
}
