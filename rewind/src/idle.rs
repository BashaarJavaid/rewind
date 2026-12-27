//! How often an idle machine uses its disk: where the queues of its block
//! devices stand, once a second.

use std::time::Duration;

use virtax_vmm::proto::saved;
use virtax_vmm::{PauseRequest, ResumeRequest, SaveRequest};

use crate::standalone::{Files, Standalone};

pub async fn run(files: &Files, seconds: u64) {
    let mut machine = Standalone::boot(files).await;
    machine
        .run("tmpfs", "mount -t tmpfs tmpfs /tmp && echo mounted")
        .await;
    let first = requests(&mut machine).await;
    let mut last = first;
    let mut moves = Vec::new();
    for second in 1..=seconds {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = requests(&mut machine).await;
        if now != last {
            moves.push(format!("{second} s: {}", now.wrapping_sub(last)));
        }
        last = now;
    }
    println!(
        "{} requests to the disk in {seconds} idle seconds, in {} of them ({})",
        last.wrapping_sub(first),
        moves.len(),
        moves.join(", ")
    );
    machine.end().await;
}

async fn requests(machine: &mut Standalone) -> u16 {
    let client = &mut machine.client;
    client
        .pause(PauseRequest::default())
        .await
        .expect("it pauses");
    let saved = client
        .save(SaveRequest::default())
        .await
        .expect("it is saved")
        .into_inner();
    client
        .resume(ResumeRequest::default())
        .await
        .expect("it resumes");
    virtax_vmm::saved::decode(&saved.bytes)
        .expect("the state reads")
        .devices
        .iter()
        .filter(|device| device.kind() == saved::Kind::Block)
        .flat_map(|device| device.transport.iter().flat_map(|all| &all.queues))
        .filter_map(|queue| queue.position)
        .fold(0, |sum: u16, position| {
            sum.wrapping_add(position.next_used as u16)
        })
}
