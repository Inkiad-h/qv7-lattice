//! Asks the winget of this PC. It changes nothing, but needs winget and the internet.
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use windows::Win32::System::Com::*;
use windows_core::{GUID, IUnknown};

/// Which ways of asking work here, for people who run everything as administrator too.
#[test]
#[ignore]
fn it_answers() {
    const FILE: &str = "Microsoft.Management.Deployment.winmd";
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("describes").join(FILE);
    println!("{:?}", std::fs::copy(from, std::env::current_exe().unwrap().with_file_name(FILE)));
    const MANAGER: GUID = GUID::from_u128(0xC53A4F16_787E_42A4_B304_29EFFB4BF597);
    // SAFETY: plain calls.
    unsafe {
        CoIncrementMTAUsage().unwrap();
        for (name, how) in [("alone", CLSCTX_LOCAL_SERVER), ("with lower trust", CLSCTX_LOCAL_SERVER | CLSCTX_ALLOW_LOWER_TRUST_REGISTRATION)] {
            let made: windows_core::Result<IUnknown> = CoCreateInstance(&MANAGER, None, how);
            println!("{name}: {:?}", made.map(drop));
        }
    }
    let start = Instant::now();
    match winget::Winget::open() {
        Err(why) => println!("no: {why}"),
        Ok(winget) => {
            let newer = winget.newer(&|| true);
            println!("{} ms: {} newer", start.elapsed().as_millis(), newer.as_ref().map_or(0, Vec::len));
            println!("{newer:#?}");
            println!("known: {:?}", winget.known().map(|k| k.into_iter().map(|(name, _)| name).collect::<Vec<_>>()));
            println!("{:?}", winget.news("Microsoft.PowerShell"));
            println!("{:?}", winget.install(winget::Wanted::Package("There.IsNoSuchApp"), &AtomicBool::new(false), &|_| {}));
            println!("{:?}", winget.install(winget::Wanted::Family("There.IsNoSuchApp_8wekyb3d8bbwe"), &AtomicBool::new(false), &|_| {}));
        }
    }
}
