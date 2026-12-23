use super::{library::Library, Model};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::{Path, PathBuf},
    ptr::NonNull,
};

pub(super) const VERSION: &str = "1.13.2";

// Layout from sherpa-onnx/c-api/c-api.h, checked against the DLL version before use.
#[repr(C)]
struct Transducer {
    encoder: *const c_char,
    decoder: *const c_char,
    joiner: *const c_char,
}

#[repr(C)]
struct OnlineModel {
    transducer: Transducer,
    paraformer: [*const c_char; 2],
    zipformer2_ctc: *const c_char,
    tokens: *const c_char,
    num_threads: i32,
    provider: *const c_char,
    debug: i32,
    model_type: *const c_char,
    modeling_unit: *const c_char,
    bpe_vocab: *const c_char,
    tokens_buf: *const c_char,
    tokens_buf_size: i32,
    nemo_ctc: *const c_char,
    t_one_ctc: *const c_char,
}

#[repr(C)]
struct FeatureConfig {
    sample_rate: i32,
    feature_dim: i32,
}

#[repr(C)]
struct CtcFst {
    graph: *const c_char,
    max_active: i32,
}

#[repr(C)]
struct OnlineConfig {
    feature: FeatureConfig,
    model: OnlineModel,
    decoding_method: *const c_char,
    max_active_paths: i32,
    enable_endpoint: i32,
    rule1: f32,
    rule2: f32,
    rule3: f32,
    hotwords_file: *const c_char,
    hotwords_score: f32,
    ctc_fst: CtcFst,
    rule_fsts: *const c_char,
    rule_fars: *const c_char,
    blank_penalty: f32,
    hotwords_buf: *const c_char,
    hotwords_buf_size: i32,
    homophone: [*const c_char; 3],
}

type Handle = *const c_void;
type Action = unsafe extern "C" fn(Handle, Handle);
type Predicate = unsafe extern "C" fn(Handle, Handle) -> i32;

struct Api {
    create: unsafe extern "C" fn(*const OnlineConfig) -> *mut c_void,
    destroy: unsafe extern "C" fn(Handle),
    stream: unsafe extern "C" fn(Handle) -> *mut c_void,
    destroy_stream: unsafe extern "C" fn(Handle),
    accept: unsafe extern "C" fn(Handle, i32, *const f32, i32),
    input_finished: unsafe extern "C" fn(Handle),
    ready: Predicate,
    decode: Action,
    endpoint: Predicate,
    reset: Action,
    result: unsafe extern "C" fn(Handle, Handle) -> *const c_char,
    destroy_result: unsafe extern "C" fn(*const c_char),
    _library: Library,
}

impl Api {
    fn load(path: &Path) -> Result<Self, String> {
        let lib = Library::open(path)?;
        unsafe {
            let version: unsafe extern "C" fn() -> *const c_char =
                lib.symbol(c"SherpaOnnxGetVersionStr")?;
            let raw = version();
            if raw.is_null() || CStr::from_ptr(raw).to_bytes() != VERSION.as_bytes() {
                return Err(format!(
                    "Требуется Sherpa-ONNX {VERSION}. Версия библиотеки не совпадает."
                ));
            }
            Ok(Self {
                create: lib.symbol(c"SherpaOnnxCreateOnlineRecognizer")?,
                destroy: lib.symbol(c"SherpaOnnxDestroyOnlineRecognizer")?,
                stream: lib.symbol(c"SherpaOnnxCreateOnlineStream")?,
                destroy_stream: lib.symbol(c"SherpaOnnxDestroyOnlineStream")?,
                accept: lib.symbol(c"SherpaOnnxOnlineStreamAcceptWaveform")?,
                input_finished: lib.symbol(c"SherpaOnnxOnlineStreamInputFinished")?,
                ready: lib.symbol(c"SherpaOnnxIsOnlineStreamReady")?,
                decode: lib.symbol(c"SherpaOnnxDecodeOnlineStream")?,
                endpoint: lib.symbol(c"SherpaOnnxOnlineStreamIsEndpoint")?,
                reset: lib.symbol(c"SherpaOnnxOnlineStreamReset")?,
                result: lib.symbol(c"SherpaOnnxGetOnlineStreamResultAsJson")?,
                destroy_result: lib.symbol(c"SherpaOnnxDestroyOnlineStreamResultJson")?,
                _library: lib,
            })
        }
    }
}

pub(super) struct Decoder {
    api: Api,
    recognizer: NonNull<c_void>,
    stream: NonNull<c_void>,
}

impl Decoder {
    pub fn open(dll: &Path, model: &Model) -> Result<Self, String> {
        fn path(value: &PathBuf) -> Result<CString, String> {
            let name = value.file_name().unwrap_or_default().to_string_lossy();
            if !value.is_absolute() || !value.is_file() {
                return Err(format!("Не найден файл Sherpa-ONNX «{name}»."));
            }
            value
                .to_str()
                .and_then(|path| CString::new(path).ok())
                .ok_or_else(|| "Некорректный путь к файлу Sherpa-ONNX.".into())
        }
        let [encoder, decoder, joiner, tokens] = [
            path(&model.encoder)?,
            path(&model.decoder)?,
            path(&model.joiner)?,
            path(&model.tokens)?,
        ];
        let api = Api::load(dll)?;
        // All unused pointers and numeric fields are optional and zero in the C API.
        let mut config: OnlineConfig = unsafe { std::mem::zeroed() };
        config.feature = FeatureConfig {
            sample_rate: model.sample_rate,
            feature_dim: model.feature_dim,
        };
        config.model.transducer = Transducer {
            encoder: encoder.as_ptr(),
            decoder: decoder.as_ptr(),
            joiner: joiner.as_ptr(),
        };
        config.model.tokens = tokens.as_ptr();
        config.model.num_threads = model.threads;
        config.model.provider = c"cpu".as_ptr();
        config.decoding_method = if model.beam_search {
            c"modified_beam_search"
        } else {
            c"greedy_search"
        }
        .as_ptr();
        config.max_active_paths = 4;
        config.enable_endpoint = i32::from(model.endpoint);
        config.rule1 = model.rule1;
        config.rule2 = model.rule2;
        config.rule3 = model.rule3;
        let recognizer = NonNull::new(unsafe { (api.create)(&config) })
            .ok_or_else(|| "Sherpa-ONNX не смог загрузить модель.".to_owned())?;
        let Some(stream) = NonNull::new(unsafe { (api.stream)(recognizer.as_ptr()) }) else {
            unsafe { (api.destroy)(recognizer.as_ptr()) };
            return Err("Sherpa-ONNX не смог создать поток распознавания.".into());
        };
        Ok(Self {
            api,
            recognizer,
            stream,
        })
    }

    pub fn push(&self, rate: i32, samples: &[f32]) {
        unsafe {
            (self.api.accept)(
                self.stream.as_ptr(),
                rate,
                samples.as_ptr(),
                samples.len() as i32,
            )
        };
        self.decode();
    }

    pub fn finish(&self) {
        unsafe { (self.api.input_finished)(self.stream.as_ptr()) };
        self.decode();
    }

    fn decode(&self) {
        let (recognizer, stream) = (self.recognizer.as_ptr(), self.stream.as_ptr());
        unsafe {
            while (self.api.ready)(recognizer, stream) != 0 {
                (self.api.decode)(recognizer, stream);
            }
        }
    }

    pub fn endpoint(&self) -> bool {
        unsafe { (self.api.endpoint)(self.recognizer.as_ptr(), self.stream.as_ptr()) != 0 }
    }

    pub fn reset(&self) {
        unsafe { (self.api.reset)(self.recognizer.as_ptr(), self.stream.as_ptr()) };
    }

    pub fn text(&self) -> String {
        #[derive(serde::Deserialize)]
        struct ResultText {
            text: String,
        }

        unsafe {
            let pointer = (self.api.result)(self.recognizer.as_ptr(), self.stream.as_ptr());
            if pointer.is_null() {
                return String::new();
            }
            let result = serde_json::from_slice::<ResultText>(CStr::from_ptr(pointer).to_bytes())
                .map(|result| result.text.trim().to_owned())
                .unwrap_or_default();
            (self.api.destroy_result)(pointer);
            result
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            (self.api.destroy_stream)(self.stream.as_ptr());
            (self.api.destroy)(self.recognizer.as_ptr());
        }
    }
}
