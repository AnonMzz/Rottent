// Offline fixture for screenshots only. Built next to a copy of the real GUI
// in a temporary directory on the Windows runner, never in the release ZIP.
use std::{
    io::{self, BufRead},
    thread,
    time::Duration,
};

fn main() {
    let mut input = io::stdin().lock().lines();
    for _ in 0..3 {
        if input.next().is_none() {
            return;
        }
    }
    println!(r#"{{"event":"ready"}}"#);
    for (n, rate) in [
        7, 9, 15, 16, 12, 14, 17, 16, 21, 17, 20, 19, 13, 16, 16, 20, 21, 19, 24, 21, 22, 18, 19,
        14, 16, 19, 21, 16, 22, 19, 19, 21, 18, 16, 18, 19,
    ]
    .into_iter()
    .enumerate()
    {
        let bytes = 2360000000u64 + n as u64 * 700000;
        println!(
            r#"{{"event":"progress","id":"0000000000000000000000000000000000000001","checking":false,"finished":false,"total":3624000000,"done":{bytes},"download":{},"upload":362144,"peers":[{{"address":"8.8.8.8:6881","received":521845022,"download":8741512,"upload":173512}},{{"address":"1.1.1.1:51312","received":441521200,"download":5620224,"upload":118304}},{{"address":"193.0.6.10:62010","received":97641245,"download":3456128,"upload":70328}},{{"address":"9.9.9.9:6881","received":53489244,"download":1345120,"upload":0}}]}}"#,
            rate * 1024000
        );
        thread::sleep(Duration::from_millis(32));
    }
    for line in input.map_while(Result::ok) {
        if line.contains("quit") {
            break;
        }
    }
}
