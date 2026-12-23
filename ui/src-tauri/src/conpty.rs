use crate::backend::Job;
use std::{
    env,
    ffi::OsStr,
    fs::File,
    io,
    mem::{self, MaybeUninit},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HANDLE, HMODULE, WAIT_OBJECT_0},
    System::{
        Console::{COORD, HPCON},
        LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        },
        Pipes::CreatePipe,
        Threading::*,
    },
};

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> i32;
type Clear = unsafe extern "system" fn(HPCON, i32) -> i32;
type Close = unsafe extern "system" fn(HPCON);

struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

pub struct PseudoConsole {
    handle: HPCON,
    resize: Resize,
    clear: Clear,
    close: Close,
    _module: Module,
}

// The actor owns the console and serializes every call using this handle.
unsafe impl Send for PseudoConsole {}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

fn hresult(code: i32) -> io::Result<()> {
    if code >= 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("ConPTY: HRESULT {code:#x}")))
    }
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (ptr::null_mut(), ptr::null_mut());
    unsafe {
        if CreatePipe(&mut read, &mut write, ptr::null(), 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        ))
    }
}

impl PseudoConsole {
    pub fn open(directory: &Path, size: COORD) -> io::Result<(Self, File, File)> {
        let (input, writer) = pipe()?;
        let (reader, output) = pipe()?;
        unsafe {
            let module = Module(LoadLibraryExW(
                wide(directory.join("conpty.dll")).as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            ));
            if module.0.is_null() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("ConPTY: {}", io::Error::last_os_error()),
                ));
            }
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {
                    mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(module.0, concat!($name, "\0").as_ptr())
                            .ok_or_else(io::Error::last_os_error)?,
                    )
                };
            }
            let create = symbol!("ConptyCreatePseudoConsole", Create);
            let resize = symbol!("ConptyResizePseudoConsole", Resize);
            let clear = symbol!("ConptyClearPseudoConsole", Clear);
            let close = symbol!("ConptyClosePseudoConsole", Close);
            let mut handle = 0;
            hresult(create(
                size,
                input.as_raw_handle(),
                output.as_raw_handle(),
                0,
                &mut handle,
            ))?;
            Ok((
                Self {
                    handle,
                    resize,
                    clear,
                    close,
                    _module: module,
                },
                File::from(reader),
                File::from(writer),
            ))
        }
    }

    pub fn resize(&self, size: COORD) -> io::Result<()> {
        hresult(unsafe { (self.resize)(self.handle, size) })
    }

    pub fn clear(&self) -> io::Result<()> {
        hresult(unsafe { (self.clear)(self.handle, 1) })
    }

    pub fn spawn(&self, cwd: &Path) -> io::Result<Shell> {
        let job = Job::new()?;
        let exe = env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "C:/Windows".into())
            .join("System32")
            .join("cmd.exe");
        let mut command = wide("cmd.exe /D /K chcp 65001>nul");
        let mut env: Vec<_> = env::vars_os()
            .filter(|(key, _)| {
                !["VERA_API_TOKEN", "TERM"]
                    .iter()
                    .any(|name| key.eq_ignore_ascii_case(name))
            })
            .collect();
        env.push(("TERM".into(), "xterm-256color".into()));
        env.sort_by_cached_key(|(key, _)| key.to_string_lossy().to_uppercase());
        let block: Vec<_> = env
            .into_iter()
            .flat_map(|(mut key, value)| {
                key.push("=");
                key.push(value);
                wide(key)
            })
            .chain([0])
            .collect();
        unsafe {
            let mut size = 0;
            InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage =
                vec![MaybeUninit::<usize>::uninit(); size.div_ceil(mem::size_of::<usize>())];
            let attrs = Attributes(storage.as_mut_ptr().cast());
            if InitializeProcThreadAttributeList(attrs.0, 1, 0, &mut size) == 0 {
                mem::forget(attrs);
                return Err(io::Error::last_os_error());
            }
            if UpdateProcThreadAttribute(
                attrs.0,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                self.handle as *const _,
                mem::size_of::<HPCON>(),
                ptr::null_mut(),
                ptr::null(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let mut startup: STARTUPINFOEXW = mem::zeroed();
            startup.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
            // The console assigns its own handles. An attached parent (cargo,
            // PowerShell, or a diagnostic runner) must never capture CMD I/O.
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
            startup.StartupInfo.hStdOutput = windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
            startup.StartupInfo.hStdError = windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
            startup.lpAttributeList = attrs.0;
            let mut process = mem::zeroed::<PROCESS_INFORMATION>();
            if CreateProcessW(
                wide(exe).as_ptr(),
                command.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                block.as_ptr().cast(),
                wide(cwd).as_ptr(),
                &startup.StartupInfo,
                &mut process,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let handle = OwnedHandle::from_raw_handle(process.hProcess);
            let thread = OwnedHandle::from_raw_handle(process.hThread);
            if let Err(error) = job.assign(&handle) {
                TerminateProcess(handle.as_raw_handle(), 1);
                return Err(error);
            }
            if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            Ok(Shell { _job: job, handle })
        }
    }
}

impl Drop for PseudoConsole {
    fn drop(&mut self) {
        unsafe { (self.close)(self.handle) };
    }
}

struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

pub struct Shell {
    _job: Job,
    handle: OwnedHandle,
}
impl Shell {
    pub fn exit_code(&self) -> Option<u32> {
        unsafe {
            if WaitForSingleObject(self.handle.as_raw_handle(), 0) != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 1;
            GetExitCodeProcess(self.handle.as_raw_handle(), &mut code);
            Some(code)
        }
    }
}
