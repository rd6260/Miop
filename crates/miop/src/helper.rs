use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Result;
use serde_json::Value;

fn dispatch(op: &str, args: Value, ctx: &mut miop_helper::Ctx) -> Result<Value> {
    if op == miop_system::privileged::POWER && miop_update::writing_in_place() {
        anyhow::bail!("the update is being written to the stick");
    }
    if let Some(done) = miop_sources::privileged::serve(op, args.clone()) {
        return done;
    }
    if let Some(done) = miop_system::privileged::serve(op, args.clone(), ctx) {
        return done;
    }
    if let Some(done) = miop_update::privileged::serve(op, args.clone(), ctx) {
        return done;
    }
    if let Some(done) = miop_vpn::serve(op, args) {
        return done;
    }
    if let Some(done) = miop_store::machine_id::serve(op) {
        return done;
    }
    miop_helper::unknown(op)
}

pub fn run() -> ExitCode {
    let Some((uid, gid)) = miop_util::session::owner() else {
        eprintln!("miop-helper: there is no {} user", miop_util::session::USER);
        return ExitCode::FAILURE;
    };
    miop_system::privileged::remember_stick_salt();
    let handler: Arc<miop_helper::Handler> = Arc::new(dispatch);
    match miop_helper::serve(
        Path::new(miop_helper::SOCKET),
        vec![uid],
        Some(gid),
        handler,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("miop-helper: {e:#}");
            ExitCode::FAILURE
        }
    }
}
