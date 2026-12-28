//! Everything a machine's devices can have changed is changed after the mark,
//! and put back by one rewind.

use virtax_vmm::{CallRequest, Characters, MarkRequest, RewindRequest};

use crate::standalone::{Files, Standalone};
use crate::tally::Tally;

const BALLOON: &str = "/sys/bus/virtio/drivers/virtio_balloon";

/// Each change, by its name and what the guest does.
const CHANGES: [(&str, &str); 3] = [
    (
        "stream",
        "/tmp/rewind-work chat & sleep 0.2; kill $!; echo a stream was refused",
    ),
    ("poke", "/tmp/rewind-work poke"),
    (
        "unbind",
        "cat /tmp/balloon > /sys/bus/virtio/drivers/virtio_balloon/unbind; echo unbound $(cat /tmp/balloon)",
    ),
];

pub async fn run(files: &Files, rounds: u64) -> bool {
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let bound = format!("ls {BALLOON} | grep -c virtio");
    // Its driver lets go of the balloon and takes it again, which has what
    // that reads of the disk read before the mark, and again at the end.
    let again = format!(
        "basename $(ls -d {BALLOON}/virtio*) > /tmp/balloon; cat /tmp/balloon > {BALLOON}/unbind; cat /tmp/balloon > {BALLOON}/bind; {bound}"
    );
    machine.run("once", &again).await;
    println!(
        "devices bound to the balloon's driver: {}",
        machine.run("bound", &bound).await
    );
    let mark = machine
        .client
        .mark(MarkRequest { hash: true })
        .await
        .expect("the machine is marked")
        .into_inner();
    let mut tally = Tally::default();
    for round in 0..rounds {
        for (name, change) in CHANGES {
            let said = machine.run(&format!("{name}{round}"), change).await;
            if round == 0 {
                println!("  {name}: {said}");
            }
        }
        // A stream of the host's, which takes the next port: nothing listens.
        let request = CallRequest {
            method: "/rewind.Nothing/Listens".into(),
            said: Some(Characters { bytes: Vec::new() }),
        };
        let mut client = machine.client.clone();
        let calling = client.call(tokio_stream::iter([request]));
        let _ = tokio::time::timeout(std::time::Duration::from_millis(200), calling).await;
        let request = RewindRequest {
            hash: true,
            copy_back: machine.copy_back,
            ..Default::default()
        };
        let reply = match machine.client.rewind(request).await {
            Ok(reply) => reply.into_inner(),
            Err(status) => {
                println!("ENDED: {}", status.message());
                break;
            }
        };
        if let Err(why) = tally.count(&mark, &reply, 0, 0) {
            println!("ENDED: {why}");
            break;
        }
    }
    tally.print_exact();
    let mut whole = tally.exact == rounds;
    if whole {
        // The driver goes on with its device, and lets go of it as one does.
        let after = machine.run("after", &bound).await;
        let again = machine.run("again", &again).await;
        println!(
            "bound after the last rewind: {after}; after its driver let go and took it again: {again}"
        );
        whole = after == "1" && again == "1";
    }
    if !whole {
        machine.print_console();
    }
    machine.end().await;
    whole
}
