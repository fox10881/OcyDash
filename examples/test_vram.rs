// Standalone check of the DXGI VRAM tracker — needs NO admin and no
// HWiNFO driver. Run: cargo run --example test_vram
// Expected on the dev machine: NVIDIA RTX 5070 Ti, ~16 GB total, used
// roughly matching Task Manager's "Dedicated GPU memory".

// the real vram.rs logs through sensors::slog — stub it for the example
#[allow(dead_code)]
mod sensors {
    pub(crate) fn slog(msg: &str) {
        println!("[sensors] {msg}");
    }
}

#[path = "../src/vram.rs"]
mod vram;

fn main() {
    let Some(mut t) = vram::VramTracker::new() else {
        eprintln!("FAIL: no DXGI adapter resolved");
        std::process::exit(1);
    };
    for round in 0..3 {
        match t.sample() {
            Some(s) => println!(
                "round {round}: {:.2} / {:.2} GB ({:.1}%)",
                s.used_gb,
                s.total_gb,
                s.used_gb / s.total_gb * 100.0
            ),
            None => println!("round {round}: query failed"),
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    // cross-check against nvidia-smi when present (NVIDIA-only sanity)
    if let Ok(out) = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=memory.used,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some((u, tot)) = s.trim().split_once(", ") {
            let (u, tot) = (
                u.trim().parse::<f64>().unwrap_or(0.0),
                tot.trim().parse::<f64>().unwrap_or(0.0),
            );
            println!(
                "nvidia-smi:  {:.2} / {:.2} GB ({:.1}%)",
                u / 1024.0,
                tot / 1024.0,
                u / tot * 100.0
            );
        }
    }
    println!("OK");
}
