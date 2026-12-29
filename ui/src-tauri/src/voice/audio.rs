use super::{library::Library, Device};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{c_char, c_long, c_ulong, c_void, CStr},
    marker::PhantomData,
    path::Path,
    ptr::NonNull,
    rc::Rc,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender},
    },
    time::Duration,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

const FRAMES: usize = 512;
const MAX_FRAMES: usize = 2048;
const QUEUE_BLOCKS: usize = 24;
fn queue_blocks(rate: u32, bursty_stt: bool) -> usize {
    // Capacity, not a prefill: packets reach the decoder immediately.
    // 48 kHz: 141 x 512 instead of 24. Protect the device callback during TinyLID / final decode.
    if bursty_stt {
        ((rate as usize * 3).div_ceil(2 * FRAMES)).clamp(QUEUE_BLOCKS, 576)
    } else {
        QUEUE_BLOCKS
    }
}
const WASAPI: i32 = 13;
const UNANTICIPATED_HOST_ERROR: i32 = -9999;

struct Apartment(PhantomData<Rc<()>>);

impl Apartment {
    fn enter() -> Result<Self, String> {
        let result = unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
        if result < 0 {
            return Err(format!(
                "Не удалось инициализировать COM для аудио (0x{:08X}).",
                result as u32
            ));
        }
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[repr(C)]
struct HostError {
    api: i32,
    code: c_long,
    text: *const c_char,
}

#[repr(C)]
struct DeviceInfo {
    version: i32,
    name: *const c_char,
    host_api: i32,
    max_input_channels: i32,
    max_output_channels: i32,
    low_input_latency: f64,
    low_output_latency: f64,
    high_input_latency: f64,
    high_output_latency: f64,
    sample_rate: f64,
}

#[repr(C)]
struct HostInfo {
    version: i32,
    kind: i32,
    name: *const c_char,
    device_count: i32,
    default_input: i32,
    default_output: i32,
}

#[repr(C)]
struct StreamParameters {
    device: i32,
    channels: i32,
    format: c_ulong,
    latency: f64,
    specific: *mut c_void,
}

type Callback = unsafe extern "C" fn(
    *const c_void,
    *mut c_void,
    c_ulong,
    *const c_void,
    c_ulong,
    *mut c_void,
) -> i32;

struct Audio {
    initialized: bool,
    terminate: unsafe extern "C" fn() -> i32,
    device_count: unsafe extern "C" fn() -> i32,
    device_info: unsafe extern "C" fn(i32) -> *const DeviceInfo,
    host_info: unsafe extern "C" fn(i32) -> *const HostInfo,
    wasapi_index: unsafe extern "C" fn(i32) -> i32,
    default_input: unsafe extern "C" fn() -> i32,
    default_output: unsafe extern "C" fn() -> i32,
    open: unsafe extern "C" fn(
        *mut *mut c_void,
        *const StreamParameters,
        *const StreamParameters,
        f64,
        c_ulong,
        c_ulong,
        Option<Callback>,
        *mut c_void,
    ) -> i32,
    start: unsafe extern "C" fn(*mut c_void) -> i32,
    active: unsafe extern "C" fn(*mut c_void) -> i32,
    close: unsafe extern "C" fn(*mut c_void) -> i32,
    abort: unsafe extern "C" fn(*mut c_void) -> i32,
    stop: unsafe extern "C" fn(*mut c_void) -> i32,
    write: unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> i32,
    error: unsafe extern "C" fn(i32) -> *const c_char,
    host_error: unsafe extern "C" fn() -> *const HostError,
    _library: Library,
    _apartment: Apartment,
}

impl Audio {
    fn open(path: &Path) -> Result<Self, String> {
        let apartment = Apartment::enter()?;
        let lib = Library::open(path)?;
        unsafe {
            let init: unsafe extern "C" fn() -> i32 = lib.symbol(c"Pa_Initialize")?;
            let error: unsafe extern "C" fn(i32) -> *const c_char =
                lib.symbol(c"Pa_GetErrorText")?;
            let mut api = Self {
                initialized: false,
                terminate: lib.symbol(c"Pa_Terminate")?,
                device_count: lib.symbol(c"Pa_GetDeviceCount")?,
                device_info: lib.symbol(c"Pa_GetDeviceInfo")?,
                host_info: lib.symbol(c"Pa_GetHostApiInfo")?,
                wasapi_index: lib.symbol(c"Pa_HostApiTypeIdToHostApiIndex")?,
                default_input: lib.symbol(c"Pa_GetDefaultInputDevice")?,
                default_output: lib.symbol(c"Pa_GetDefaultOutputDevice")?,
                open: lib.symbol(c"Pa_OpenStream")?,
                start: lib.symbol(c"Pa_StartStream")?,
                active: lib.symbol(c"Pa_IsStreamActive")?,
                close: lib.symbol(c"Pa_CloseStream")?,
                abort: lib.symbol(c"Pa_AbortStream")?,
                stop: lib.symbol(c"Pa_StopStream")?,
                write: lib.symbol(c"Pa_WriteStream")?,
                error,
                host_error: lib.symbol(c"Pa_GetLastHostErrorInfo")?,
                _library: lib,
                _apartment: apartment,
            };
            let status = init();
            if status < 0 {
                return Err(api.message(status));
            }
            api.initialized = true;
            Ok(api)
        }
    }

    fn message(&self, code: i32) -> String {
        let error = unsafe { (self.error)(code) };
        let detail = if error.is_null() {
            "PortAudio".into()
        } else {
            unsafe { CStr::from_ptr(error) }.to_string_lossy()
        };
        let host = (code == UNANTICIPATED_HOST_ERROR)
            .then(|| unsafe { (self.host_error)().as_ref() })
            .flatten()
            .filter(|host| !host.text.is_null());
        if let Some(host) = host {
            let text: String = unsafe { CStr::from_ptr(host.text) }
                .to_string_lossy()
                .chars()
                .take(360)
                .map(|symbol| if symbol.is_control() { ' ' } else { symbol })
                .collect();
            return format!(
                "Ошибка аудиоустройства ({code}): {detail}. Код драйвера {}: {text}",
                host.code
            );
        }
        format!("Ошибка аудиоустройства ({code}): {detail}.")
    }

    fn info(&self, index: i32, output: bool) -> Option<&DeviceInfo> {
        if index < 0 {
            return None;
        }
        unsafe { (self.device_info)(index).as_ref() }.filter(|info| {
            if output {
                info.max_output_channels > 0
            } else {
                info.max_input_channels > 0
            }
        })
    }

    fn selected(
        &self,
        selected: &Device,
        output: bool,
    ) -> Result<Option<(i32, &DeviceInfo)>, String> {
        let count = unsafe { (self.device_count)() };
        if count < 0 {
            return Err(self.message(count));
        }
        let name = selected.name.to_lowercase();
        let host = selected.host_api.to_lowercase();
        for index in 0..count {
            let Some(info) = self.info(index, output) else {
                continue;
            };
            let Some(api) = (unsafe { (self.host_info)(info.host_api).as_ref() }) else {
                continue;
            };
            if equal_name(info.name, &name) && equal_name(api.name, &host) {
                return Ok(Some((index, info)));
            }
        }
        Ok(None)
    }

    fn choose(
        &self,
        selected: Option<&Device>,
        output: bool,
    ) -> Result<(i32, &DeviceInfo), String> {
        if let Some(selected) = selected {
            if let Some(device) = self.selected(selected, output)? {
                return Ok(device);
            }
        }
        let api = unsafe { (self.wasapi_index)(WASAPI) };
        if api >= 0 {
            if let Some(host) = unsafe { (self.host_info)(api).as_ref() } {
                let index = if output {
                    host.default_output
                } else {
                    host.default_input
                };
                if let Some(info) = self.info(index, output) {
                    return Ok((index, info));
                }
            }
        }
        let index = unsafe {
            if output {
                (self.default_output)()
            } else {
                (self.default_input)()
            }
        };
        self.info(index, output)
            .map(|info| (index, info))
            .ok_or_else(|| {
                if output {
                    "Windows не нашла доступное устройство вывода звука.".into()
                } else {
                    "Windows не нашла доступный микрофон.".into()
                }
            })
    }
}

fn equal_name(name: *const c_char, lower: &str) -> bool {
    !name.is_null()
        && unsafe { CStr::from_ptr(name) }
            .to_string_lossy()
            .to_lowercase()
            == lower
}

#[derive(Deserialize, Serialize)]
pub(super) struct AudioDevice {
    #[serde(flatten)]
    device: Device,
    index: i32,
    direction: String,
    channels: i32,
    default_samplerate: f64,
    is_default: bool,
    #[serde(skip)]
    host_kind: i32,
}

type SelectedDevices = (Vec<AudioDevice>, Option<Device>);

pub(super) fn devices(
    path: &Path,
    input: Option<&Device>,
    output: Option<&Device>,
) -> Result<[SelectedDevices; 2], String> {
    let audio = Audio::open(path)?;
    Ok([list(&audio, input, false)?, list(&audio, output, true)?])
}

fn list(audio: &Audio, selected: Option<&Device>, output: bool) -> Result<SelectedDevices, String> {
    let count = unsafe { (audio.device_count)() };
    if count < 0 {
        return Err(audio.message(count));
    }
    let name = |pointer: *const c_char| {
        if pointer.is_null() {
            return None;
        }
        let value = unsafe { CStr::from_ptr(pointer) }.to_string_lossy();
        (!value.is_empty() && value.len() <= 512).then(|| value.into_owned())
    };
    let default = audio.choose(None, output).ok().map(|(index, _)| index);
    let active = audio.choose(selected, output).ok().map(|(index, _)| index);
    let devices: Vec<_> = (0..count)
        .filter_map(|index| {
            let info = audio.info(index, output)?;
            let host = unsafe { (audio.host_info)(info.host_api).as_ref() }?;
            Some(AudioDevice {
                device: Device {
                    name: name(info.name)?,
                    host_api: name(host.name)?,
                },
                index,
                direction: if output { "output" } else { "input" }.into(),
                channels: if output {
                    info.max_output_channels
                } else {
                    info.max_input_channels
                },
                default_samplerate: info.sample_rate,
                is_default: default == Some(index),
                host_kind: host.kind,
            })
        })
        .collect();
    let active = devices
        .iter()
        .find(|info| active == Some(info.index))
        .map(|info| info.device.clone());
    Ok((visible_devices(devices, selected), active))
}

fn visible_devices(devices: Vec<AudioDevice>, selected: Option<&Device>) -> Vec<AudioDevice> {
    // PortAudio enumerates the same Windows endpoints again for MME and
    // DirectSound. WASAPI enumerates the actual input/output endpoints with
    // their full names. Fall back to the default host API if WASAPI is absent.
    let Some(preferred_api) = devices
        .iter()
        .find(|device| device.host_kind == WASAPI)
        .or_else(|| devices.iter().find(|device| device.is_default))
        .or_else(|| devices.first())
        .map(|device| device.host_kind)
    else {
        return devices;
    };
    // Preserve a previously saved legacy selection without guessing which
    // truncated MME name belongs to which WASAPI endpoint.
    let legacy = selected.and_then(|selected| {
        devices.iter().find(|entry| {
            entry.host_kind != preferred_api
                && entry.device.name.to_lowercase() == selected.name.to_lowercase()
                && entry
                    .device
                    .host_api
                    .eq_ignore_ascii_case(&selected.host_api)
        })
    });
    let legacy_index = legacy.map(|entry| entry.index);
    let equivalent = legacy.and_then(|legacy| {
        let mut matches = devices.iter().filter(|entry| {
            entry.host_kind == preferred_api
                && entry.device.name.to_lowercase() == legacy.device.name.to_lowercase()
        });
        let first = matches.next()?;
        // Identical friendly names can refer to multiple distinct endpoints.
        matches.next().is_none().then_some(first.index)
    });

    devices
        .into_iter()
        .filter(|entry| {
            (entry.host_kind == preferred_api && Some(entry.index) != equivalent)
                || Some(entry.index) == legacy_index
        })
        .take(64)
        .collect()
}

impl Drop for Audio {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { (self.terminate)() };
        }
    }
}

pub(super) struct Block {
    length: usize,
    data: [f32; MAX_FRAMES],
}

impl Block {
    pub fn samples(&self) -> &[f32] {
        &self.data[..self.length]
    }
}

struct CallbackState {
    send: SyncSender<Block>,
    dropped: AtomicU32,
}

unsafe extern "C" fn capture(
    source: *const c_void,
    _: *mut c_void,
    frames: c_ulong,
    _: *const c_void,
    flags: c_ulong,
    private: *mut c_void,
) -> i32 {
    let state = unsafe { &*private.cast::<CallbackState>() };
    let length = frames as usize;
    if length > MAX_FRAMES || flags & 2 != 0 {
        state.dropped.fetch_add(1, Ordering::Relaxed);
        return 0;
    }
    if length > 0 {
        let mut block = Block {
            length,
            data: [0.0; MAX_FRAMES],
        };
        if !source.is_null() {
            let input = unsafe { std::slice::from_raw_parts(source.cast::<f32>(), length) };
            block.data[..length].copy_from_slice(input);
        }
        if state.send.try_send(block).is_err() {
            state.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
    0
}

// The desktop smoke test feeds an independent paced synthetic producer into
// the exact same PortAudio callback and queue. No capture device is opened.
#[cfg(feature = "desktop-smoke")]
pub(super) struct FixtureCapture {
    state: CallbackState,
}
#[cfg(feature = "desktop-smoke")]
impl FixtureCapture {
    pub fn new(rate: i32) -> (Self, Receiver<Block>) {
        let (send, recv) = sync_channel(queue_blocks(rate as u32, true));
        (
            Self {
                state: CallbackState {
                    send,
                    dropped: AtomicU32::new(0),
                },
            },
            recv,
        )
    }
    pub fn push(&self, samples: &[f32]) -> Result<(), String> {
        unsafe {
            capture(
                samples.as_ptr().cast(),
                std::ptr::null_mut(),
                samples.len() as c_ulong,
                std::ptr::null(),
                0,
                (&self.state as *const CallbackState).cast_mut().cast(),
            );
        }
        if self.state.dropped.load(Ordering::Relaxed) == 0 {
            Ok(())
        } else {
            Err("Synthetic microphone callback dropped audio".into())
        }
    }
}
pub(super) struct Microphone {
    audio: Audio,
    stream: NonNull<c_void>,
    rx: Receiver<Block>,
    callback: Box<CallbackState>,
    pub rate: i32,
}

impl Microphone {
    pub fn open(
        path: &Path,
        selected: Option<&Device>,
        strict: bool,
        bursty_stt: bool,
    ) -> Result<Self, String> {
        let audio = Audio::open(path)?;
        let (device, info) = match selected.filter(|_| strict) {
            Some(selected) => audio
                .selected(selected, false)?
                .ok_or("Выбранный микрофон недоступен.")?,
            None => audio.choose(selected, false)?,
        };
        let rate = info.sample_rate;
        if !rate.is_finite() || !(8000.0..=192000.0).contains(&rate) {
            return Err("Микрофон вернул неподдерживаемую частоту дискретизации.".into());
        }
        let params = StreamParameters {
            device,
            channels: 1,
            format: 1,
            latency: info.low_input_latency,
            specific: std::ptr::null_mut(),
        };
        let (send, rx) = sync_channel(queue_blocks(rate as u32, bursty_stt));
        let mut callback = Box::new(CallbackState {
            send,
            dropped: AtomicU32::new(0),
        });
        let mut stream = std::ptr::null_mut();
        let status = unsafe {
            (audio.open)(
                &mut stream,
                &params,
                std::ptr::null(),
                rate,
                FRAMES as c_ulong,
                0,
                Some(capture),
                (&mut *callback as *mut CallbackState).cast(),
            )
        };
        if status < 0 {
            return Err(audio.message(status));
        }
        let stream = NonNull::new(stream).ok_or("Микрофон не открыл поток.")?;
        Ok(Self {
            audio,
            stream,
            rx,
            callback,
            rate: rate.round() as i32,
        })
    }

    pub fn start(&self) -> Result<(), String> {
        let status = unsafe { (self.audio.start)(self.stream.as_ptr()) };
        if status < 0 {
            Err(self.audio.message(status))
        } else {
            Ok(())
        }
    }

    pub fn receive(&self) -> Result<Option<Block>, String> {
        if self.callback.dropped.load(Ordering::Relaxed) != 0 {
            return Err("При захвате потеряна часть звука. Повторите фразу.".into());
        }
        match self.rx.recv_timeout(Duration::from_millis(150)) {
            Ok(block) => Ok(Some(block)),
            Err(RecvTimeoutError::Timeout)
                if unsafe { (self.audio.active)(self.stream.as_ptr()) } == 1 =>
            {
                Ok(None)
            }
            Err(_) => Err("Микрофон отключён или остановился.".into()),
        }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // PortAudio closes the stream and stops callbacks before their context is dropped.
        unsafe { (self.audio.close)(self.stream.as_ptr()) };
    }
}

pub(super) struct Speaker {
    audio: Audio,
    stream: NonNull<c_void>,
    rate: u32,
    channels: usize,
}

impl Speaker {
    pub fn open(path: &Path, selected: Option<&Device>) -> Result<Self, String> {
        let audio = Audio::open(path)?;
        let (device, info) = audio.choose(selected, true)?;
        let rate = info.sample_rate;
        if !rate.is_finite() || !(8000.0..=192000.0).contains(&rate) {
            return Err("Устройство вывода вернуло неподдерживаемую частоту.".into());
        }
        let max_channels = info.max_output_channels.min(2) as usize;
        let mut last_error = "Не удалось открыть устройство вывода звука.".to_owned();
        for channels in (1..=max_channels).rev() {
            let params = StreamParameters {
                device,
                channels: channels as i32,
                format: 1,
                latency: info.low_output_latency,
                specific: std::ptr::null_mut(),
            };
            let mut stream = std::ptr::null_mut();
            let code = unsafe {
                (audio.open)(
                    &mut stream,
                    std::ptr::null(),
                    &params,
                    rate,
                    FRAMES as c_ulong,
                    0,
                    None,
                    std::ptr::null_mut(),
                )
            };
            if code < 0 {
                last_error = audio.message(code);
                continue;
            }
            if let Some(stream) = NonNull::new(stream) {
                return Ok(Self {
                    audio,
                    stream,
                    rate: rate.round() as u32,
                    channels,
                });
            }
        }
        Err(last_error)
    }

    pub fn play(
        &self,
        samples: &[f32],
        source_rate: u32,
        cancelled: &std::sync::atomic::AtomicBool,
        playing: impl FnOnce() -> Result<(), String>,
        mut render: Option<&mut super::echo::Render>,
    ) -> Result<(), String> {
        let stream = self.stream.as_ptr();
        let status = unsafe { (self.audio.start)(stream) };
        if status < 0 {
            return Err(self.audio.message(status));
        }
        let frame_count = ((samples.len() as u64 * u64::from(self.rate)
            + u64::from(source_rate) / 2)
            / u64::from(source_rate))
        .max(1) as usize;
        let step = (samples.len() - 1) as f64 / (frame_count - 1).max(1) as f64;
        let mut buffer = [0.0_f32; FRAMES * 2];
        let mut reference = [0.0_f32; FRAMES];
        let mut playing = Some(playing);
        for offset in (0..frame_count).step_by(FRAMES) {
            if cancelled.load(Ordering::Acquire) {
                // Abort on the stream owner thread, discarding queued audio.
                let code = unsafe { (self.audio.abort)(stream) };
                return if code < 0 {
                    Err(self.audio.message(code))
                } else {
                    Ok(())
                };
            }
            let count = (frame_count - offset).min(FRAMES);
            for frame in 0..count {
                let position = (offset + frame) as f64 * step;
                let index = (position as usize).min(samples.len() - 1);
                let next = (index + 1).min(samples.len() - 1);
                let fraction = (position - index as f64) as f32;
                let value = samples[index] + fraction * (samples[next] - samples[index]);
                buffer[frame * self.channels..(frame + 1) * self.channels].fill(value);
                if render.is_some() {
                    reference[frame] = value;
                }
            }
            if let Some(render) = render.as_deref_mut() {
                render.push(self.rate as i32, &reference[..count]);
            }
            let code =
                unsafe { (self.audio.write)(stream, buffer.as_ptr().cast(), count as c_ulong) };
            // Samples were accepted even if the device underflowed before this write.
            if code < 0 && code != -9980 {
                return Err(self.audio.message(code));
            }
            if let Some(started) = playing.take() {
                started()?;
            }
        }
        let code = unsafe {
            if cancelled.load(Ordering::Acquire) {
                (self.audio.abort)(stream)
            } else {
                (self.audio.stop)(stream)
            }
        };
        if code < 0 {
            Err(self.audio.message(code))
        } else {
            Ok(())
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        unsafe { (self.audio.close)(self.stream.as_ptr()) };
    }
}

#[cfg(all(test, feature = "desktop-smoke"))]
#[path = "callback_smoke.rs"]
mod callback_smoke;

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Com::{CoGetApartmentType, APTTYPE_MTA};

    fn device(
        index: i32,
        name: &str,
        host_api: &str,
        host_kind: i32,
        is_default: bool,
    ) -> AudioDevice {
        AudioDevice {
            device: Device {
                name: name.into(),
                host_api: host_api.into(),
            },
            index,
            direction: "input".into(),
            channels: 1,
            default_samplerate: 48000.0,
            is_default,
            host_kind,
        }
    }

    #[test]
    fn prefers_wasapi_and_keeps_distinct_endpoints_with_the_same_friendly_name() {
        let visible = visible_devices(
            vec![
                device(0, "Микрофон (USB)", "MME", 2, false),
                device(1, "Микрофон (USB)", "Windows DirectSound", 1, false),
                device(2, "Микрофон (USB)", "Windows WASAPI", WASAPI, true),
                device(3, "Микрофон (USB)", "Windows WASAPI", WASAPI, false),
                device(4, "Микрофон (Realtek)", "Windows WASAPI", WASAPI, false),
            ],
            None,
        );
        assert_eq!(
            visible.iter().map(|d| d.index).collect::<Vec<_>>(),
            vec![2, 3, 4]
        );
    }

    #[test]
    fn legacy_selected_device_is_kept_without_an_exact_duplicate() {
        let selected = Device {
            name: "USB microphone".into(),
            host_api: "MME".into(),
        };
        let visible = visible_devices(
            vec![
                device(0, "USB microphone", "MME", 2, false),
                device(1, "USB microphone", "Windows DirectSound", 1, false),
                device(2, "USB microphone", "Windows WASAPI", WASAPI, true),
                device(3, "Speakers", "Windows WASAPI", WASAPI, false),
            ],
            Some(&selected),
        );
        assert_eq!(
            visible.iter().map(|d| d.index).collect::<Vec<_>>(),
            vec![0, 3]
        );
    }

    #[test]
    fn absent_wasapi_uses_one_available_host_and_preserves_a_truncated_selection() {
        let selected = Device {
            name: "Legacy USB".into(),
            host_api: "MME".into(),
        };
        let visible = visible_devices(
            vec![
                device(0, "Legacy USB", "MME", 2, false),
                device(1, "Legacy USB microphone", "Windows DirectSound", 1, true),
                device(2, "Speakers", "Windows DirectSound", 1, false),
                device(3, "Speakers", "MME", 2, false),
            ],
            Some(&selected),
        );
        assert_eq!(
            visible.iter().map(|d| d.index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    #[test]
    #[ignore = "requires Windows audio devices and PortAudio"]
    fn lists_live_windows_audio_endpoints_without_opening_streams() {
        let library = std::env::var_os("VERA_LIVE_PORTAUDIO").expect("specify PortAudio DLL");
        let [input, output] = devices(Path::new(&library), None, None).unwrap();
        for (direction, (entries, active)) in [("input", input), ("output", output)] {
            if let Some(first) = entries.first() {
                assert!(entries
                    .iter()
                    .all(|entry| entry.host_kind == first.host_kind));
            }
            if let Some(active) = active {
                assert!(entries.iter().any(|entry| entry.device == active));
            }
            println!("{direction}: {}", serde_json::to_string(&entries).unwrap());
        }
    }

    #[test]
    fn portaudio_thread_enters_and_leaves_com_mta() {
        std::thread::spawn(|| {
            let mut apartment = 0;
            let mut qualifier = 0;
            {
                let _guard = Apartment::enter().unwrap();
                assert_eq!(
                    unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) },
                    0
                );
                assert_eq!(apartment, APTTYPE_MTA);
            }
            assert_ne!(
                unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) },
                0
            );
        })
        .join()
        .unwrap();
    }
}
