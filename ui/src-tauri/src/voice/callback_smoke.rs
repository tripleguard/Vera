//! Real-time fixture into the native callback and actual bounded queue. No audio device is opened.
use super::{capture, queue_blocks, CallbackState, FRAMES};
use crate::{
    backend::Launch,
    voice::{asr, wave, Settings},
};
use std::{
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::sync_channel,
    },
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires pinned local TinyASR helper and a synthetic 48 kHz PCM16 test asset"]
fn paced_native_callback_delivers_every_block() {
    let path = PathBuf::from(
        std::env::var_os("VERA_ASR_CALLBACK_FIXTURE").expect("explicit test WAV required"),
    );
    let root =
        PathBuf::from(std::env::var_os("VERA_ASR_TEST_ROOT").expect("explicit checkout required"));
    let bytes = std::fs::read(path).unwrap();
    let (rate, pcm) = wave::parse(&bytes).unwrap();
    assert_eq!(rate, 48000);
    let cap = queue_blocks(rate as u32, true);
    let mut cfg = Settings::new(
        Launch {
            root: root.clone(),
            packaged: false,
        },
        &serde_json::json!({}),
        &root,
    )
    .unwrap();
    cfg.experiment = Some(asr::Experiment {
        dir: root.join("build/tinyasr-lab"),
        lang: "ru".into(),
        fixed: false,
    });
    for threads in [1, 2] {
        cfg.model.threads = threads;
        let mut d = asr::Decoder::open(&cfg).unwrap();
        let (send, rx) = sync_channel(cap);
        let stop = AtomicBool::new(false);
        let cb = CallbackState {
            send,
            dropped: AtomicU32::new(0),
        };
        let t = Instant::now();
        let mut total = 0usize;
        let mut service = Vec::new();
        let mut partial = None;
        thread::scope(|scope| {
            scope.spawn(|| {
                let mut sent = 0;
                let mut x = [0.0; FRAMES];
                for block in pcm.chunks(FRAMES * 2) {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let n = block.len() / 2;
                    for (dst, src) in x.iter_mut().zip(block.chunks_exact(2)) {
                        *dst = i16::from_le_bytes([src[0], src[1]]) as f32 / 32768.0
                    }
                    sent += n;
                    thread::sleep(
                        (t + Duration::from_secs_f64(sent as f64 / rate as f64))
                            .saturating_duration_since(Instant::now()),
                    );
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    unsafe {
                        capture(
                            x.as_ptr().cast(),
                            ptr::null_mut(),
                            n as _,
                            ptr::null(),
                            0,
                            (&cb as *const CallbackState).cast_mut().cast(),
                        );
                    }
                }
            });
            while let Ok(block) = rx.recv_timeout(Duration::from_secs(2)) {
                let now = Instant::now();
                d.push(rate, block.samples()).unwrap();
                service.push(now.elapsed().as_micros() as u64);
                total += block.samples().len();
                if partial.is_none() && !d.text().is_empty() {
                    partial = Some(t.elapsed())
                }
                if d.endpoint() {
                    break;
                }
            }
            stop.store(true, Ordering::Release);
        });
        let drops = cb.dropped.load(Ordering::Relaxed);
        let text = d.text();
        let partial = partial.unwrap();
        assert!(partial < Duration::from_secs(4));
        assert!(d.endpoint());
        assert_eq!(drops, 0);
        assert!(text.to_lowercase().contains("файл"));
        service.sort_unstable();
        let rtf = service.iter().sum::<u64>() as f64 / 1e6 / (total as f64 / rate as f64);
        eprintln!("CALLBACK threads={threads} cap={cap} drops={drops} partial_ms={} final_ms={} push_p95_ms={:.2} push_max_ms={:.2} RTF={rtf:.3}",partial.as_millis(),t.elapsed().as_millis(),service[service.len()*95/100] as f64/1000.,service.last().unwrap().to_owned() as f64/1000.);
        assert!(rtf < 1.0);
        d.reset().unwrap();
        assert!(d.text().is_empty());
        assert!(!d.endpoint());
    }
}
