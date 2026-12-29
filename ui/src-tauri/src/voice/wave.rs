use super::{asr::Decoder, background::Stream, phase, utterance, Phase, Report, Settings};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    thread,
    time::Duration,
};

const MAX_WAVE: u64 = 8 * 1024 * 1024;
const INVALID: &str = "Ожидается тестовый WAV с одним каналом PCM16.";

pub(super) fn record(path: &Path, rate: u32, pcm: &[f32]) -> Result<(), String> {
    use std::fs::OpenOptions;
    let file = match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(crate::err(error)),
    };
    let mut out = std::io::BufWriter::new(file);
    let length = (pcm.len() * 2) as u32;
    let mut write = || -> std::io::Result<()> {
        out.write_all(b"RIFF")?;
        out.write_all(&(length + 36).to_le_bytes())?;
        out.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x01\0")?;
        out.write_all(&rate.to_le_bytes())?;
        out.write_all(&(rate * 2).to_le_bytes())?;
        out.write_all(b"\x02\0\x10\0data")?;
        out.write_all(&length.to_le_bytes())?;
        for &sample in pcm {
            out.write_all(&((sample * f32::from(i16::MAX)) as i16).to_le_bytes())?;
        }
        out.flush()
    };
    write().map_err(crate::err)
}

pub(super) fn transcribe(
    settings: &Settings,
    path: &Path,
    out: &mut impl Write,
) -> Result<Report, (Phase, String)> {
    let bytes = read_wave(path).map_err(|error| (Phase::Audio, crate::err(error)))?;
    let (rate, pcm) = parse(&bytes).map_err(|error| (Phase::Audio, error.into()))?;
    phase(out, Phase::Model)?;
    let mut decoder = Decoder::open(settings).map_err(|error| (Phase::Model, error))?;
    phase(out, Phase::Capture)?;
    feed(&mut decoder, rate, pcm, Some(out))?;
    decoder
        .push(rate, &vec![0.0; rate as usize / 4])
        .map_err(|e| (Phase::Capture, e))?;
    decoder.finish().map_err(|e| (Phase::Capture, e))?;
    Ok(utterance(decoder.text(), &settings.activation))
}

pub(super) fn listen<W: Write>(
    settings: &Settings,
    directory: &Path,
    out: &mut W,
) -> Result<Report, (Phase, String)> {
    phase(out, Phase::Model)?;
    let mut decoder = Decoder::open(settings).map_err(|message| (Phase::Model, message))?;
    let mut stream = Stream::new(settings)?;
    phase(out, Phase::WakeIdle)?;
    for index in 0.. {
        let path = directory.join(format!("wake-{index}.wav"));
        let bytes = loop {
            match read_wave(&path) {
                Ok(bytes) => break bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    stream.expire(out)?;
                    thread::sleep(Duration::from_millis(40));
                }
                Err(error) => return Err((Phase::Capture, crate::err(error))),
            }
        };
        let (rate, pcm) = parse(&bytes).map_err(|error| (Phase::Capture, error.into()))?;
        let realtime = std::env::var("VERA_SMOKE_ASR_REALTIME").as_deref() == Ok("1");
        if realtime {
            let (capture, rx) = super::audio::FixtureCapture::new(rate);
            let echo = if std::env::var("VERA_SMOKE_ASR_ECHO").as_deref() == Ok("1") {
                settings
                    .echo
                    .as_deref()
                    .map(super::echo::Bridge::open)
                    .transpose()
                    .map_err(|e| (Phase::Capture, crate::err(e)))?
            } else {
                None
            };
            let start = std::time::Instant::now();
            let wall = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            std::fs::write(
                directory.join(format!("wake-callback-{index}.started")),
                wall.to_string(),
            )
            .map_err(|e| (Phase::Capture, crate::err(e)))?;
            let (total, mut costs, lag) = thread::scope(|scope| -> Result<_, (Phase, String)> {
                let producer = scope.spawn(move || -> Result<(), String> {
                    let mut count = 0usize;
                    let mut echo_cursor = None;
                    let mut samples = [0.; 512];
                    for block in pcm
                        .chunks(1024)
                        .chain(std::iter::repeat_n(&[][..], (rate as usize / 512).max(1)))
                    {
                        let n = if block.is_empty() {
                            samples.len()
                        } else {
                            block.len() / 2
                        };
                        samples.fill(0.);
                        for (dst, s) in samples.iter_mut().zip(block.chunks_exact(2)) {
                            *dst = i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.;
                        }
                        count += n;
                        thread::sleep(
                            (start + Duration::from_secs_f64(count as f64 / rate as f64))
                                .saturating_duration_since(std::time::Instant::now()),
                        );
                        if let Some(echo) = &echo {
                            echo.synthetic_echo(rate, &mut samples[..n], &mut echo_cursor);
                        }
                        capture.push(&samples[..n])?;
                    }
                    Ok(())
                });
                let mut total = 0usize;
                let mut costs = Vec::new();
                let mut lag = Duration::ZERO;
                for packet in rx {
                    let before = std::time::Instant::now();
                    stream.feed(&mut decoder, rate, packet.samples(), out)?;
                    total += packet.samples().len();
                    costs.push(before.elapsed().as_micros() as u64);
                    lag = lag.max(
                        start
                            .elapsed()
                            .saturating_sub(Duration::from_secs_f64(total as f64 / rate as f64)),
                    );
                }
                producer
                    .join()
                    .map_err(|_| (Phase::Capture, "Fixture producer failed".into()))?
                    .map_err(|e| (Phase::Capture, e))?;
                Ok((total, costs, lag))
            })?;
            costs.sort_unstable();
            let result = serde_json::json!({"frames":total,"dropped":0,"rtf":costs.iter().sum::<u64>() as f64/1e6/(total as f64/rate as f64),
                "p95_ms":costs.get(costs.len()*95/100).copied().unwrap_or(0) as f64/1000.,"lag_ms":lag.as_millis()});
            std::fs::write(
                directory.join(format!("wake-callback-{index}.json")),
                result.to_string(),
            )
            .map_err(|e| (Phase::Capture, crate::err(e)))?;
        } else {
            let mut samples = [0.; 512];
            for block in pcm.chunks(1024) {
                let n = block.len() / 2;
                for (dst, s) in samples.iter_mut().zip(block.chunks_exact(2)) {
                    *dst = i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.;
                }
                stream.feed(&mut decoder, rate, &samples[..n], out)?;
            }
            samples.fill(0.);
            for _ in 0..(rate as usize / 512).max(1) {
                stream.feed(&mut decoder, rate, &samples, out)?;
            }
        }
        stream.test_finish(&mut decoder, out)?;
    }
    unreachable!()
}

fn read_wave(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_WAVE + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn feed<W: Write>(
    decoder: &mut Decoder,
    rate: i32,
    pcm: &[u8],
    mut out: Option<&mut W>,
) -> Result<(), (Phase, String)> {
    let realtime = std::env::var("VERA_SMOKE_ASR_REALTIME").as_deref() == Ok("1");
    let start = std::time::Instant::now();
    let mut count = 0usize;
    let mut partial = super::Partial::default();
    let mut compute = Duration::ZERO;
    let mut lag = Duration::ZERO;
    let mut ended = false;
    let mut samples = [0.0; 512];
    for block in pcm.chunks(samples.len() * 2) {
        let length = block.len() / 2;
        for (sample, bytes) in samples.iter_mut().zip(block.chunks_exact(2)) {
            *sample = f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0;
        }
        count += length;
        if realtime {
            thread::sleep(
                (start + Duration::from_secs_f64(count as f64 / rate as f64))
                    .saturating_duration_since(std::time::Instant::now()),
            );
        }
        let now = std::time::Instant::now();
        decoder
            .push(rate, &samples[..length])
            .map_err(|e| (Phase::Capture, e))?;
        compute += now.elapsed();
        if realtime {
            lag = lag.max(
                start
                    .elapsed()
                    .saturating_sub(Duration::from_secs_f64(count as f64 / rate as f64)),
            );
        }
        if let Some(w) = out.as_deref_mut() {
            partial.show(decoder, w)?;
        }
        if (realtime || std::env::var("VERA_SMOKE_ASR_FIRST_ENDPOINT").as_deref() == Ok("1"))
            && decoder.endpoint()
            && !decoder.text().is_empty()
        {
            ended = true;
            break;
        }
    }
    if std::env::var("VERA_SMOKE_ASR_METRICS").as_deref() == Ok("1") {
        eprintln!(
            "ASR_METRIC {} {} {} {}",
            count,
            compute.as_micros(),
            lag.as_micros(),
            ended
        );
    }
    Ok(())
}

pub(super) fn parse(bytes: &[u8]) -> Result<(i32, &[u8]), &'static str> {
    if bytes.len() as u64 > MAX_WAVE
        || bytes.get(..4) != Some(b"RIFF")
        || bytes.get(8..12) != Some(b"WAVE")
    {
        return Err(INVALID);
    }
    let mut rest = &bytes[12..];
    let mut sample_rate = None;
    let mut data = None;
    while let Some(header) = rest.get(..8) {
        let length = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let chunk = rest.get(8..8 + length).ok_or(INVALID)?;
        match &header[..4] {
            b"fmt " if chunk.len() >= 16 => {
                if chunk[..4] != [1, 0, 1, 0] || chunk[12..16] != [2, 0, 16, 0] {
                    return Err(INVALID);
                }
                let rate = i32::from_le_bytes(chunk[4..8].try_into().unwrap());
                if !(8000..=192000).contains(&rate) {
                    return Err(INVALID);
                }
                sample_rate = Some(rate);
            }
            b"data" if !chunk.is_empty() && chunk.len() % 2 == 0 => data = Some(chunk),
            _ => {}
        }
        rest = rest.get(8 + length + length % 2..).ok_or(INVALID)?;
    }
    sample_rate.zip(data).ok_or(INVALID)
}
