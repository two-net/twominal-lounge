//! Goes through a whole visit in the browsers that people use (PLT-2). `OPERATING.md` says how to
//! run this, and `tests/browser/visit.ts` what happens in it.

mod pnpm;
mod service;
mod support;

use pnpm::pnpm;
use service::Service;
use tokio::task::spawn_blocking;

/// Takes the browser from the variable `BROWSER`.
#[tokio::test]
#[ignore = "opens and downloads real browsers"]
async fn a_whole_visit_works() {
    let service = Service::start_in_network("browsers").await;
    let variables = [("LOUNGE", format!("http://{}", service.address))];
    // Not on this thread, because the service needs it to answer.
    let visit = spawn_blocking(move || {
        pnpm(&["install", "--frozen-lockfile"], &[]);
        pnpm(&["exec", "node", "visit.ts"], &variables);
    });
    visit.await.unwrap();
}
