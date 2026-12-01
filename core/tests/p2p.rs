use filetrans_core::{Node, RecvHandler};
use std::path::PathBuf;
use std::sync::Arc;

struct NoopRecv;
impl RecvHandler for NoopRecv {
    fn on_start(&self, _: &str, _: u64) {}
    fn on_progress(&self, _: &str, _: u64, _: u64) {}
    fn on_done(&self, _: &str, _: u64, _: &str) {}
}

fn tmp(sub: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("filetrans-core-test-{}-{sub}", std::process::id()));
    p
}

#[tokio::test]
async fn ping_and_transfer() {
    let dir_b = tmp("b");
    let dir_a = tmp("a");
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::create_dir_all(&dir_a).unwrap();

    let node_b = Node::start(dir_b.clone()).await.unwrap();
    node_b.set_recv_handler(Arc::new(NoopRecv));
    let node_a = Node::start(dir_a.clone()).await.unwrap();

    let ticket = node_b.ticket();
    println!("ticket: {ticket}");

    // connectivity
    let rtt = node_a.ping(&ticket).await.unwrap();
    println!("ping rtt: {rtt:?}");

    // prepare a 5MB file
    let file = dir_a.join("hello.bin");
    let data = vec![0xABu8; 5_000_000];
    std::fs::write(&file, &data).unwrap();

    let report = node_a.send_file(&ticket, &file, None).await.unwrap();
    println!("sent {} bytes in {:?} ({:.2} Mbps)", report.bytes, report.elapsed, report.mbps);

    // verify integrity
    let got = std::fs::read(dir_b.join("hello.bin")).unwrap();
    assert_eq!(got.len(), data.len(), "size mismatch");
    assert_eq!(got, data, "content mismatch");
    println!("verify OK");
}
