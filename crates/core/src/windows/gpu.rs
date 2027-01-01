//! The Direct3D device a recording works on, so that its pictures can stay on
//! the GPU (D130).

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
    ID3D11VideoDevice,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::core::Interface;

use crate::mf::Answer;

/// A part of a picture, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Part {
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(crate) struct Gpu {
    pub(crate) device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Gpu {
    /// The GPU that drives `monitor`: its encoder takes the pictures where
    /// they are. Without a monitor, the first GPU of the PC. If there is none,
    /// or `real` is off, the CPU does the work.
    pub(crate) fn new(monitor: Option<HMONITOR>, real: bool) -> Answer<Gpu> {
        let adapter = monitor.map(driving).transpose()?.flatten();
        let kind = if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE };
        let video = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        let plain = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let cpu = (D3D_DRIVER_TYPE_WARP, plain, None);
        let all = [(kind, video, adapter.as_ref()), (kind, plain, adapter.as_ref()), cpu];

        let mut result = Err(windows::core::Error::empty());
        for (kind, flags, adapter) in if real { &all[..] } else { &all[2..] } {
            let (mut device, mut context) = (None, None);
            // SAFETY: both pointers are to variables of ours.
            let created = unsafe {
                D3D11CreateDevice(
                    *adapter,
                    *kind,
                    HMODULE::default(),
                    *flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
            result = created.map(|()| (device, context));
            if let Ok((Some(device), Some(context))) = result {
                // SAFETY: takes no pointers. Media Foundation works on the
                // device from threads of its own.
                let _ = unsafe { device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
                return Ok(Gpu { device, context });
            }
        }
        Err(result.err().unwrap_or_else(windows::core::Error::empty))
    }

    /// Whether it can convert colours for video by itself.
    pub(crate) fn has_video(&self) -> bool {
        self.device.cast::<ID3D11VideoDevice>().is_ok()
    }

    fn texture(&self, width: u32, height: u32) -> Answer<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut texture = None;
        // SAFETY: both pointers are to variables of ours.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture))? };
        texture.ok_or_else(windows::core::Error::empty)
    }

    /// Copies `part` of `from`, a texture of this device, into one of its own.
    pub(crate) fn cut(&self, from: &ID3D11Texture2D, part: Part) -> Answer<ID3D11Texture2D> {
        let to = self.texture(part.width, part.height)?;
        let area = D3D11_BOX {
            left: part.left,
            top: part.top,
            front: 0,
            right: part.left + part.width,
            bottom: part.top + part.height,
            back: 1,
        };
        // SAFETY: both are textures of this device. Direct3D copies nothing
        // if the area reaches out of `from`.
        unsafe { self.context.CopySubresourceRegion(&to, 0, 0, 0, 0, from, 0, Some(&area)) };
        Ok(to)
    }

    /// A texture with `pixels`: rows of blue, green, red and a byte that means
    /// nothing.
    pub(crate) fn draw(&self, pixels: &[u8], width: u32, height: u32) -> Answer<ID3D11Texture2D> {
        assert_eq!(pixels.len(), width as usize * height as usize * 4, "{width}x{height}");
        let texture = self.texture(width, height)?;
        // SAFETY: `pixels` has as many bytes as the texture, just checked.
        unsafe { self.context.UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), width * 4, 0) };
        Ok(texture)
    }
}

/// The GPU that `monitor` is connected to.
fn driving(monitor: HMONITOR) -> Answer<Option<IDXGIAdapter>> {
    // SAFETY: takes no pointers.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    // SAFETY: takes no pointers. Past the last GPU it fails.
    let adapters = (0..).map_while(|n| unsafe { factory.EnumAdapters1(n) }.ok());
    for adapter in adapters {
        // SAFETY: the same for the monitors of one GPU.
        let mut outputs = (0..).map_while(|n| unsafe { adapter.EnumOutputs(n) }.ok());
        // SAFETY: takes no pointers of ours.
        if outputs.any(|output| unsafe { output.GetDesc() }.is_ok_and(|desc| desc.Monitor == monitor)) {
            return Ok(Some(adapter.cast()?));
        }
    }
    Ok(None)
}
