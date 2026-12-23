use std::{ffi::CStr, os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        LOAD_LIBRARY_SEARCH_SYSTEM32,
    },
};

pub(super) struct Library(HMODULE);

impl Library {
    pub fn open(path: &Path) -> Result<Self, String> {
        if !path.is_absolute() || !path.is_file() {
            return Err("Не найдена библиотека голосового ввода.".into());
        }
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let handle = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if handle.is_null() {
            return Err(format!(
                "Не удалось загрузить библиотеку голосового ввода ({})",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self(handle))
    }

    /// The caller supplies the signature from the DLL's C header.
    pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Result<T, String> {
        assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<usize>());
        let pointer = unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }.ok_or_else(|| {
            format!(
                "В голосовой библиотеке отсутствует {}.",
                name.to_string_lossy()
            )
        })?;
        Ok(unsafe { std::mem::transmute_copy(&pointer) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}
