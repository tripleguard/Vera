use super::{background::Wake, phase, sherpa::Decoder, utterance, Phase, Report, Settings};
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
    let decoder =
        Decoder::open(&settings.sherpa, &settings.model).map_err(|error| (Phase::Model, error))?;
    phase(out, Phase::Capture)?;
    feed(&decoder, rate, pcm);
    decoder.push(rate, &vec![0.0; rate as usize / 4]);
    decoder.finish();
    Ok(utterance(decoder.text(), &settings.activation))
}

pub(super) fn listen(
    settings: &Settings,
    directory: &Path,
    out: &mut impl Write,
) -> Result<Report, (Phase, String)> {
    phase(out, Phase::Model)?;
    let decoder = Decoder::open(&settings.sherpa, &settings.model)
        .map_err(|message| (Phase::Model, message))?;
    let mut wake = Wake::new(settings);
    phase(out, Phase::WakeIdle)?;
    for index in 0.. {
        let path = directory.join(format!("wake-{index}.wav"));
        let bytes = loop {
            match read_wave(&path) {
                Ok(bytes) => break bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    wake.expire(out)?;
                    thread::sleep(Duration::from_millis(40));
                }
                Err(error) => return Err((Phase::Capture, crate::err(error))),
            }
        };
        let (rate, pcm) = parse(&bytes).map_err(|error| (Phase::Capture, error.into()))?;
        feed(&decoder, rate, pcm);
        decoder.push(rate, &vec![0.0; rate as usize]);
        wake.phrase(&decoder.text(), out)?;
        decoder.reset();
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

fn feed(decoder: &Decoder, rate: i32, pcm: &[u8]) {
    let mut samples = [0.0; 512];
    for block in pcm.chunks(samples.len() * 2) {
        let length = block.len() / 2;
        for (sample, bytes) in samples.iter_mut().zip(block.chunks_exact(2)) {
            *sample = f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0;
        }
        decoder.push(rate, &samples[..length]);
    }
}

fn parse(bytes: &[u8]) -> Result<(i32, &[u8]), &'static str> {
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
