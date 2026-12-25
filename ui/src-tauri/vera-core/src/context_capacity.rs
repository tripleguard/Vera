//! Admission hints for managed local GGUF. A plan is *not* an observed slot or
//! a benchmark. No tensor load, extra model process or unbounded metadata walk.
use std::{collections::BTreeMap, fs::File, io::{self, Read}, path::Path};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
const PREFIX: u64 = 2 * MIB;
const HYBRID_PREFIX: u64 = 16 * MIB;
const STEPS: [usize; 8] = [131_072, 65_536, 32_768, 16_384, 8192, 4096, 2048, 1024];

#[derive(Clone, Debug, Default)]
pub struct ModelCapacity {
    pub trained: Option<usize>,
    /// Linear F16 KV bound, using verified full-attention geometry where available.
    pub kv_bytes_per_token_f16: Option<u64>,
    /// Recurrent state and bounded runtime state snapshots, not scaled with tokens or Q8.
    pub fixed_state_bytes: u64,
    pub weight_bytes: u64,
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> { Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?)) }
    fn u64(&mut self) -> Option<u64> { Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?)) }
    fn len(&mut self) -> Option<usize> { self.u64()?.try_into().ok() }
    fn string(&mut self) -> Option<&'a [u8]> { let n = self.len()?; self.take(n) }
    fn skip(&mut self, kind: u32, extended: bool) -> Option<()> {
        if kind == 8 { self.string()?; return Some(()); }
        if kind == 9 {
            let subtype = self.u32()?;
            let count = self.len()?;
            if subtype == 8 {
                // Normal startup does not walk the tokenizer. The optional
                // hybrid metadata pass skips lengths only, with a byte and entry cap.
                if count > if extended { 524_288 } else { 8192 } { return None; }
                for _ in 0..count { self.string()?; }
            } else {
                self.take(width(subtype)?.checked_mul(count)?)?;
            }
            return Some(());
        }
        self.take(width(kind)?)?;
        Some(())
    }
}
fn width(kind: u32) -> Option<usize> {
    match kind {
        0 | 1 | 7 => Some(1), 2 | 3 => Some(2),
        4 | 5 | 6 => Some(4), 10 | 11 | 12 => Some(8),
        _ => None,
    }
}

fn parse_header(bytes: &[u8], extended: bool) -> Option<(ModelCapacity,bool)> {
    let mut r = Reader(bytes);
    if r.take(4)? != b"GGUF" || !matches!(r.u32()?, 2 | 3) { return None; }
    let _tensors = r.u64()?;
    let count = usize::try_from(r.u64()?).ok()?;
    let mut arch = None;
    let mut numbers = BTreeMap::new();
    let mut read = 0;
    let mut recurrent_override = false;
    for _ in 0..count.min(512) {
        let key = std::str::from_utf8(r.string()?).ok()?;
        if key.len() > 256 { return None; }
        let kind = r.u32()?;
        // GGUF permits metadata in any order. Stop at a large tokenizer only
        // when the architecture/context facts were already read. Unavailable
        // KV geometry below conservatively prevents larger auto windows.
        if !extended && key.starts_with("tokenizer.") && arch.is_some() { break; }
        if key.ends_with(".attention.recurrent_layers") { recurrent_override = true; }
        if key == "general.architecture" && kind == 8 {
            let name = std::str::from_utf8(r.string()?).ok()?;
            if name.len() > 64 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                return None;
            }
            arch = Some(name);
        } else if matches!(kind, 4 | 10) {
            let value = if kind == 4 { u64::from(r.u32()?) } else { r.u64()? };
            if numbers.insert(key, value).is_some() { return None; }
        } else {
            r.skip(kind, extended)?;
        }
        read += 1;
    }
    let arch = arch?;
    let complete = read == count;
    let hybrid = matches!(arch, "qwen35" | "qwen35moe");
    let get = |key: &str| numbers.get(format!("{arch}.{key}").as_str()).copied();
    let trained = get("context_length")
        .filter(|n| (1024..=4_194_304).contains(n))
        .and_then(|n| usize::try_from(n).ok());
    // The linear term must not count recurrent layers as full attention when
    // an entire, bounded metadata block proves the regular Qwen3.5 schedule.
    // References: llama.cpp 75a48a905, qwen35.cpp load_arch_hparams and
    // llama-hparams.cpp n_embd_r/n_embd_s. Unknown/overridden layouts keep
    // the all-layer linear bound and a conservative recurrent reserve.
    let mut fixed_state_bytes = 0;
    let kv = (|| {
        if !matches!(arch, "llama" | "qwen2" | "qwen3" | "qwen3moe" | "qwen35" | "qwen35moe" | "mistral" | "gemma" | "gemma2" | "gemma3") { return None; }
        let blocks = get("block_count")?;
        let heads = get("attention.head_count_kv")?;
        let dim = || get("embedding_length")?.checked_div(get("attention.head_count")?);
        let k = get("attention.key_length").or_else(dim)?;
        let v = get("attention.value_length").or_else(dim)?;
        if !(1..=1024).contains(&blocks) || !(1..=1024).contains(&heads) || !(1..=4096).contains(&k) || !(1..=4096).contains(&v) { return None; }
        let mut full = blocks;
        if hybrid {
            let state_per_layer = (||{
                let conv=get("ssm.conv_kernel").filter(|n|(1..=64).contains(n))?;
                let inner=get("ssm.inner_size").filter(|n|(1..=131_072).contains(n))?;
                let state=get("ssm.state_size").filter(|n|(1..=4096).contains(n))?;
                let groups=get("ssm.group_count").filter(|n|(1..=1024).contains(n))?;
                let rank=get("ssm.time_step_rank").filter(|n|(1..=1024).contains(n))?;
                if state.checked_mul(rank)?!=inner{return None}
                let conv_state=(conv-1).checked_mul(inner.checked_add(2*groups*state)?)?;
                let recurrent=inner.checked_mul(state)?;
                conv_state.checked_add(recurrent)?.checked_mul(4)
            })();
            if let Some(state)=state_per_layer {
                let mut recurrent=blocks;
                let mtp=get("nextn_predict_layers").unwrap_or(0);
                if complete && !recurrent_override && mtp<blocks {
                    let trunk=blocks-mtp;
                    if let Some(interval)=get("full_attention_interval").filter(|n|(2..=trunk).contains(n)) {
                        // Round attention layers up and recurrent layers up independently.
                        // Dense MTP layers are also counted, even if this runtime omits their KV.
                        full=trunk.div_ceil(interval).checked_add(mtp)?;
                        recurrent=trunk-trunk/interval;
                    }
                }
                // One live recurrent state plus up to four configured checkpoints.
                // It stays F32 even when the ordinary attention KV uses Q8.
                fixed_state_bytes=state.checked_mul(recurrent)?.checked_mul(5)?;
            }
        }
        full.checked_mul(heads)?.checked_mul(k.checked_add(v)?)?.checked_mul(2)
    })();
    let needs_extended=hybrid && !complete && get("full_attention_interval").is_some();
    Some((ModelCapacity { trained, kv_bytes_per_token_f16: kv, fixed_state_bytes, weight_bytes: 0 },needs_extended))
}

#[cfg(test)]
fn parse(bytes:&[u8])->Option<ModelCapacity>{parse_header(bytes,false).map(|(cap,_)|cap)}

impl ModelCapacity {
    pub fn read(path: &Path, auto: bool) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut prefix = Vec::new();
        (&mut file).take(PREFIX).read_to_end(&mut prefix)?;
        let (mut cap, extended) = parse_header(&prefix,false).unwrap_or_default();
        if auto && extended {
            // Only hybrid Auto needs the complete key list. Tokenizer strings
            // are skipped, never allocated or interpreted. A truncated or
            // unusually large header retains the conservative first estimate.
            let left=HYBRID_PREFIX.saturating_sub(prefix.len() as u64);
            (&mut file).take(left).read_to_end(&mut prefix)?;
            if let Some((full,_))=parse_header(&prefix,true) { cap=full; }
        }
        cap.weight_bytes = size;
        // A single shard's file length is not total model size.
        if path.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.contains("-of-")) {
            cap.kv_bytes_per_token_f16 = None;
            cap.fixed_state_bytes = 0;
            cap.weight_bytes = 0;
        }
        Ok(cap)
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapacityPlan {
    /// User's explicit setting or the auto policy's ceiling.
    pub requested: usize,
    pub planned: usize,
    pub reason: &'static str,
}

/// Host and GPU budgets are deliberately separate. Never add VRAM to RAM; an
/// integrated GPU may draw from the same physical memory. A partial-offload
/// configuration is planned as if all weights/KV could occupy host RAM.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct HostMemory { pub physical:u64, pub commit:u64 }

pub fn plan(cap: &ModelCapacity, auto: bool, requested: usize, host_free: Option<HostMemory>, gpu_free: Option<u64>, q8: bool, economy_or_vision: bool) -> CapacityPlan {
    let requested = if auto { 131_072 } else { requested.clamp(1024, 262_144) };
    let ceiling = requested.min(cap.trained.unwrap_or(requested));
    if !auto {
        return CapacityPlan { requested, planned: ceiling, reason: if ceiling < requested {"model_limit"} else {"manual"} };
    }
    let candidate = |bound| STEPS.into_iter().find(|&n| n <= bound).unwrap_or(1024);
    let fallback = candidate(ceiling.min(if host_free.is_some_and(|m| m.physical.min(m.commit) < 4 * GIB) { 2048 } else { 8192 }));
    let Some(bytes) = cap.kv_bytes_per_token_f16.filter(|_| cap.trained.is_some() && cap.weight_bytes > 0) else {
        return CapacityPlan { requested, planned: fallback, reason: "unknown_memory_geometry" };
    };
    let Some(host_free) = host_free else {
        return CapacityPlan { requested, planned: fallback, reason: "unknown_host_memory" };
    };
    // Q8 block storage (34/32 bytes) rounded upward and with allocation
    // headroom. GPU backend limits still have to be confirmed at startup.
    let bytes = if q8 { bytes.saturating_mul(5).div_ceil(8) } else { bytes };
    let required = |n: usize, reserve: u64| {
        cap.weight_bytes.saturating_add(cap.fixed_state_bytes).saturating_add(bytes.saturating_mul(n as u64).saturating_mul(5)/4).saturating_add(reserve)
    };
    for n in STEPS {
        if n > ceiling || (economy_or_vision && n > 8192) { continue; }
        let full_gpu = host_free.physical >= 4 * GIB && host_free.commit >= 4 * GIB && gpu_free.is_some_and(|free| free >= required(n, 2 * GIB));
        // Do not allocate gigantic CPU context just because virtual memory
        // exists: long CPU prefill also competes with the desktop.
        // Count full weights and cache in BOTH budgets. A separate 2 GiB
        // private-commit reserve avoids double-applying the 4 GiB physical
        // desktop working-set margin to memory-backed GGUF weights.
        let host = n <= 32_768 && host_free.physical >= required(n, 4 * GIB)
            && host_free.commit >= required(n, 2 * GIB);
        if full_gpu || host {
            return CapacityPlan { requested, planned: n, reason: if full_gpu {"gpu_estimate"} else {"host_estimate"} };
        }
    }
    CapacityPlan { requested, planned: 1024, reason: "memory_limited" }
}

#[cfg(windows)]
pub fn host_available() -> Option<HostMemory> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // MEMORYSTATUSEX has numeric fields; Windows requires dwLength set.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0)
        .then_some(HostMemory{physical:status.ullAvailPhys,commit:status.ullAvailPageFile})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn host(n:u64)->Option<HostMemory>{Some(HostMemory{physical:n,commit:n})}
    fn strv(b: &mut Vec<u8>, s: &str) { b.extend((s.len() as u64).to_le_bytes()); b.extend(s.as_bytes()); }
    fn header() -> Vec<u8> {
        let mut b = b"GGUF".to_vec(); b.extend(3u32.to_le_bytes()); b.extend(0u64.to_le_bytes()); b.extend(6u64.to_le_bytes());
        strv(&mut b, "general.architecture"); b.extend(8u32.to_le_bytes()); strv(&mut b, "qwen35");
        for (s,v) in [("context_length",262144u32),("block_count",32),("attention.head_count_kv",4),("attention.key_length",256),("attention.value_length",256)] {
            strv(&mut b, &format!("qwen35.{s}")); b.extend(4u32.to_le_bytes()); b.extend(v.to_le_bytes());
        }
        b
    }
    #[test]
    fn gguf_bounded_and_hybrid_conservative() {
        let b=header(); let c=parse(&b).unwrap();
        assert_eq!(c.trained,Some(262144)); assert_eq!(c.kv_bytes_per_token_f16,Some(131072));
        for i in 0..b.len() { assert!(parse(&b[..i]).is_none()); }
        let mut bad=b.clone();bad[24..32].copy_from_slice(&u64::MAX.to_le_bytes()); assert!(parse(&bad).is_none());
    }
    #[test]
    fn regular_qwen35_counts_attention_and_bounded_f32_state() {
        let mut b=header();
        b[16..24].copy_from_slice(&12u64.to_le_bytes());
        for (key,val) in [("full_attention_interval",4u32),("ssm.conv_kernel",4),("ssm.inner_size",4096),("ssm.state_size",128),("ssm.group_count",16),("ssm.time_step_rank",32)] {
            strv(&mut b,&format!("qwen35.{key}"));b.extend(4u32.to_le_bytes());b.extend(val.to_le_bytes());
        }
        let mut cap=parse(&b).unwrap();
        assert_eq!(cap.kv_bytes_per_token_f16,Some(32768));
        assert_eq!(cap.fixed_state_bytes,548864*4*24*5);
        cap.weight_bytes=5_627_044_256;
        let measured=HostMemory{physical:11_114_487_808,commit:9_450_700_800};
        assert_eq!(plan(&cap,true,8192,Some(measured),None,false,true).planned,8192);
        let low_commit=HostMemory{commit:5*GIB,..measured};
        assert_eq!(plan(&cap,true,8192,Some(low_commit),None,false,true).planned,1024);
        // An override may occur AFTER tokenizer metadata. The fast prefix
        // cannot prove a regular schedule, and neither can the complete
        // metadata once the override is present.
        b[16..24].copy_from_slice(&14u64.to_le_bytes());
        strv(&mut b,"tokenizer.ggml.tokens");b.extend(9u32.to_le_bytes());b.extend(8u32.to_le_bytes());b.extend(1u64.to_le_bytes());strv(&mut b,"fixture");
        strv(&mut b,"qwen35.attention.recurrent_layers");b.extend(9u32.to_le_bytes());b.extend(7u32.to_le_bytes());b.extend(32u64.to_le_bytes());b.extend([1u8;32]);
        let (prefix,needs_extended)=parse_header(&b,false).unwrap();
        assert!(needs_extended);
        assert_eq!(prefix.kv_bytes_per_token_f16,Some(131072));
        let (full,_)=parse_header(&b,true).unwrap();
        assert_eq!(full.kv_bytes_per_token_f16,Some(131072));
        assert!(full.fixed_state_bytes>=cap.fixed_state_bytes);
    }
    #[test]
    fn selects_stages_by_model_memory_and_profile() {
        let mut c=ModelCapacity{trained:Some(262144),kv_bytes_per_token_f16:Some(256*1024),fixed_state_bytes:0,weight_bytes:4*GIB};
        for n in STEPS {
            c.trained=Some(n);
            assert_eq!(plan(&c,true,8192,host(64*GIB),Some(80*GIB),false,false).planned,n);
        }
        c.trained=Some(262144);
        assert_eq!(plan(&c,true,8192,host(8*GIB),None,false,false).planned,1024);
        assert_eq!(plan(&c,true,8192,host(32*GIB),None,false,false).planned,32768);
        assert_eq!(plan(&c,true,8192,host(32*GIB),Some(16*GIB),false,false).planned,32768);
        assert_eq!(plan(&c,true,8192,host(64*GIB),Some(80*GIB),false,true).planned,8192);
        assert_eq!(plan(&c,false,16384,host(2*GIB),None,false,false).planned,16384);
        c.trained=Some(4096); assert_eq!(plan(&c,false,32768,None,None,false,false).planned,4096);
        assert_eq!(plan(&ModelCapacity::default(),true,65536,None,Some(80*GIB),false,false).planned,8192);
        assert_eq!(plan(&ModelCapacity::default(),true,65536,host(2*GIB),None,false,false).planned,2048);
    }
    #[test]
    fn capacity_stress_is_bounded_and_memory_conservative() {
        for trained in STEPS.into_iter().chain([262144]) {
            for weights_gib in [1,3,5,10,20,60] {
                for host_gib in [1,2,4,8,12,16,24,32,64,128] {
                    for gpu_gib in [0,2,4,8,12,24,48,80] {
                        let c=ModelCapacity{trained:Some(trained),kv_bytes_per_token_f16:Some(128*1024),fixed_state_bytes:0,weight_bytes:weights_gib*GIB};
                        let f16=plan(&c,true,8192,host(host_gib*GIB),Some(gpu_gib*GIB),false,false);
                        let q8=plan(&c,true,8192,host(host_gib*GIB),Some(gpu_gib*GIB),true,false);
                        let eco=plan(&c,true,8192,host(host_gib*GIB),Some(gpu_gib*GIB),false,true);
                        assert!(STEPS.contains(&f16.planned) && f16.planned<=trained.max(1024));
                        assert!(q8.planned>=f16.planned && q8.planned<=trained.max(1024));
                        assert!(eco.planned<=8192 && eco.planned<=trained.max(1024));
                    }
                }
            }
        }
    }

}
