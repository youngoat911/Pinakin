//! Media Foundation, the part of Windows that encodes and decodes video, and
//! writes and reads MP4 files (D130, D131).
//!
//! Its DLLs are loaded when a recording starts or gets read. The N editions of
//! Windows come without them, and so does Windows Server. With a normal import,
//! `pinakin.exe` wouldn't start there at all, not even for a screenshot.

use std::ffi::{CStr, c_void};
use std::path::Path;
use std::{io, mem, ptr};

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFAttributes, IMFByteStream, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType, IMFSample,
    IMFSinkWriter, IMFSourceReader, MF_ACCESSMODE_READ, MF_FILE_ACCESSMODE, MF_FILE_FLAGS, MF_FILE_OPENMODE,
    MF_FILEFLAGS_ALLOW_WRITE_SHARING, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_VERSION, MFSTARTUP_LITE,
};
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::w;

use crate::error::{Error, Result};

/// What Windows answers, before it is given a message for people.
pub(crate) type Answer<T> = windows::core::Result<T>;

type Create = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;

/// The functions Pinakin calls, with the signatures from Microsoft's headers.
/// Everything else goes through the objects they make.
struct Functions {
    startup: unsafe extern "system" fn(u32, u32) -> HRESULT,
    shutdown: unsafe extern "system" fn() -> HRESULT,
    create_attributes: unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT,
    create_media_type: Create,
    create_sample: Create,
    create_surface_buffer:
        unsafe extern "system" fn(*const GUID, *mut c_void, u32, BOOL, *mut *mut c_void) -> HRESULT,
    create_device_manager: unsafe extern "system" fn(*mut u32, *mut *mut c_void) -> HRESULT,
    create_sink_writer:
        unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT,
    create_file: unsafe extern "system" fn(
        MF_FILE_ACCESSMODE,
        MF_FILE_OPENMODE,
        MF_FILE_FLAGS,
        PCWSTR,
        *mut *mut c_void,
    ) -> HRESULT,
    create_source_reader: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT,
}

impl Functions {
    fn load(platform: PCWSTR, read_write: PCWSTR) -> Result<Functions> {
        let (platform, read_write) = (Dll::load(platform)?, Dll::load(read_write)?);
        // SAFETY: the fields have the signatures of these functions.
        unsafe {
            Ok(Functions {
                startup: platform.function(c"MFStartup")?,
                shutdown: platform.function(c"MFShutdown")?,
                create_attributes: platform.function(c"MFCreateAttributes")?,
                create_media_type: platform.function(c"MFCreateMediaType")?,
                create_sample: platform.function(c"MFCreateSample")?,
                create_surface_buffer: platform.function(c"MFCreateDXGISurfaceBuffer")?,
                create_device_manager: platform.function(c"MFCreateDXGIDeviceManager")?,
                create_sink_writer: read_write.function(c"MFCreateSinkWriterFromURL")?,
                create_file: platform.function(c"MFCreateFile")?,
                create_source_reader: read_write.function(c"MFCreateSourceReaderFromByteStream")?,
            })
        }
    }
}

/// A DLL from the system folder. It stays loaded.
struct Dll(HMODULE);

impl Dll {
    fn load(name: PCWSTR) -> Result<Dll> {
        // SAFETY: the name ends in a zero.
        let dll = unsafe { LoadLibraryExW(name.0, ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if dll.is_null() { Err(missing(io::Error::last_os_error())) } else { Ok(Dll(dll)) }
    }

    /// # Safety
    /// `F` must be a pointer to a function with the signature of `name`.
    unsafe fn function<F: Copy>(&self, name: &CStr) -> Result<F> {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: the DLL is loaded, and the name ends in a zero.
        let found = unsafe { GetProcAddress(self.0, name.as_ptr().cast()) };
        let found = found.ok_or_else(|| missing(io::Error::last_os_error()))?;
        // SAFETY: both are pointers to a function, and the caller vouches for
        // the signature.
        Ok(unsafe { mem::transmute_copy(&found) })
    }
}

fn missing(why: io::Error) -> Error {
    Error::EncoderUnavailable(format!(
        "this Windows has no Media Foundation ({why}); on an N edition, add the \"Media Feature Pack\" in \
         Settings > Optional features and restart the PC, and on Windows Server add the feature \"Media \
         Foundation\""
    ))
}

/// Calls `create` with a place for the object it makes.
fn made<T: Interface>(create: impl FnOnce(*mut *mut c_void) -> HRESULT) -> Answer<T> {
    let mut object = ptr::null_mut();
    create(&mut object).ok()?;
    if object.is_null() {
        return Err(E_POINTER.into());
    }
    // SAFETY: the callers ask only for the interface that `create` makes, and
    // the reference to it is ours.
    Ok(unsafe { T::from_raw(object) })
}

/// Media Foundation, started on this thread. Dropping it stops it again, so
/// what was made with it has to be gone by then.
pub(crate) struct MediaFoundation(Functions);

impl MediaFoundation {
    pub(crate) fn start() -> Result<MediaFoundation> {
        let functions = Functions::load(PCWSTR(w!("mfplat.dll")), PCWSTR(w!("mfreadwrite.dll")))?;
        // SAFETY: takes no pointers. `LITE` leaves out the part for networks.
        unsafe { (functions.startup)(MF_VERSION, MFSTARTUP_LITE) }
            .ok()
            .map_err(|e| Error::EncoderUnavailable(format!("starting Media Foundation: {e}")))?;
        Ok(MediaFoundation(functions))
    }

    pub(crate) fn attributes(&self) -> Answer<IMFAttributes> {
        // SAFETY: `to` has room for the object.
        made(|to| unsafe { (self.0.create_attributes)(to, 8) })
    }

    pub(crate) fn media_type(&self) -> Answer<IMFMediaType> {
        // SAFETY: `to` has room for the object.
        made(|to| unsafe { (self.0.create_media_type)(to) })
    }

    pub(crate) fn sample(&self) -> Answer<IMFSample> {
        // SAFETY: `to` has room for the object.
        made(|to| unsafe { (self.0.create_sample)(to) })
    }

    /// A buffer that stands for `texture`, which stays where it is.
    pub(crate) fn surface_buffer(&self, texture: &ID3D11Texture2D) -> Answer<IMFMediaBuffer> {
        let iid = &ID3D11Texture2D::IID;
        // SAFETY: that is the interface of `texture`, and `to` has room for
        // the object.
        let buffer: IMFMediaBuffer =
            made(|to| unsafe { (self.0.create_surface_buffer)(iid, texture.as_raw(), 0, false.into(), to) })?;
        // SAFETY: takes no pointers of ours.
        let len = unsafe { buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()? };
        // SAFETY: that is how much the texture holds.
        unsafe { buffer.SetCurrentLength(len)? };
        Ok(buffer)
    }

    /// Lets the encoder and the colour conversion work on `device`.
    pub(crate) fn device_manager(&self, device: &ID3D11Device) -> Answer<IMFDXGIDeviceManager> {
        let mut token = 0;
        // SAFETY: both pointers are to variables of ours.
        let manager: IMFDXGIDeviceManager =
            made(|to| unsafe { (self.0.create_device_manager)(&mut token, to) })?;
        // SAFETY: the token is the one that came with the manager.
        unsafe { manager.ResetDevice(device, token)? };
        Ok(manager)
    }

    /// Creates the file at `path`, or empties it.
    pub(crate) fn sink_writer(&self, path: &Path, attributes: &IMFAttributes) -> Answer<IMFSinkWriter> {
        let (path, no_stream) = (HSTRING::from(path), ptr::null_mut());
        // SAFETY: the path ends in a zero, and `to` has room for the object.
        made(|to| unsafe {
            (self.0.create_sink_writer)(PCWSTR(path.as_ptr()), no_stream, attributes.as_raw(), to)
        })
    }

    /// Opens the file at `path` to read from it, also while it is written.
    ///
    /// There is a shorter way that takes a URL. It doesn't know paths with
    /// `\\?\` in front, and that is what `canonicalize` gives.
    pub(crate) fn source_reader(&self, path: &Path, options: &IMFAttributes) -> Answer<IMFSourceReader> {
        let path = HSTRING::from(path);
        let (access, open) = (MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST);
        let share = MF_FILEFLAGS_ALLOW_WRITE_SHARING;
        // SAFETY: the path ends in a zero, and `to` has room for the object.
        let file: IMFByteStream =
            made(|to| unsafe { (self.0.create_file)(access, open, share, PCWSTR(path.as_ptr()), to) })?;
        // SAFETY: both are objects of ours, and `to` has room for the new one.
        made(|to| unsafe { (self.0.create_source_reader)(file.as_raw(), options.as_raw(), to) })
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        // SAFETY: it was started, and is stopped once.
        let _ = unsafe { (self.0.shutdown)() };
    }
}

/// A value for [`set`].
pub(crate) enum Value<'a> {
    Number(u32),
    /// A size or a ratio.
    Pair(u32, u32),
    Id(GUID),
    Object(&'a IUnknown),
}

/// Sets attributes, or the parts of a media type.
pub(crate) fn set<const N: usize>(attributes: &IMFAttributes, values: [(GUID, Value); N]) -> Answer<()> {
    for (key, value) in &values {
        // SAFETY: the pointers are to variables of ours, and objects are
        // counted.
        unsafe {
            match value {
                Value::Number(n) => attributes.SetUINT32(key, *n)?,
                Value::Pair(a, b) => attributes.SetUINT64(key, u64::from(*a) << 32 | u64::from(*b))?,
                Value::Id(id) => attributes.SetGUID(key, id)?,
                Value::Object(object) => attributes.SetUnknown(key, *object)?,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_media_foundation_the_error_names_what_to_install() {
        let here = PCWSTR(w!("kernel32.dll"));
        for (platform, read_write) in [
            (PCWSTR(w!("pinakin-missing.dll")), here),
            (here, PCWSTR(w!("pinakin-missing.dll"))),
            (here, here),
        ] {
            let e = Functions::load(platform, read_write).err().expect("loaded from the wrong DLL");
            assert_eq!(e.code(), "encoder_unavailable", "{e}");
            assert!(e.to_string().contains("Media Feature Pack"), "{e}");
        }
    }
}
