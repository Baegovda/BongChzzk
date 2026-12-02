//! Media Foundation decoders: H.264 (DXVA via D3D11 when asked, software otherwise) and AAC.

use std::mem::ManuallyDrop;

use windows::core::{Interface, GUID};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Multithread, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

pub type R<T> = Result<T, String>;

fn e<E: std::fmt::Display>(ctx: &'static str) -> impl FnOnce(E) -> String {
    move |err| format!("{ctx}: {err}")
}

/// Per-thread COM + MF lifetime guard.
pub struct MfThread;

impl MfThread {
    pub fn init() -> R<MfThread> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(e("MFStartup"))?;
        }
        Ok(MfThread)
    }
}

impl Drop for MfThread {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn make_input_sample(data: &[u8], time: i64, dur: i64, key: bool) -> R<IMFSample> {
    unsafe {
        let buf = MFCreateMemoryBuffer(data.len() as u32).map_err(e("MFCreateMemoryBuffer"))?;
        let mut p: *mut u8 = std::ptr::null_mut();
        buf.Lock(&mut p, None, None).map_err(e("Lock"))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        buf.Unlock().map_err(e("Unlock"))?;
        buf.SetCurrentLength(data.len() as u32).map_err(e("SetCurrentLength"))?;
        let s = MFCreateSample().map_err(e("MFCreateSample"))?;
        s.AddBuffer(&buf).map_err(e("AddBuffer"))?;
        s.SetSampleTime(time).map_err(e("SetSampleTime"))?;
        if dur > 0 {
            let _ = s.SetSampleDuration(dur);
        }
        if key {
            let _ = s.SetUINT32(&MFSampleExtension_CleanPoint, 1);
        }
        Ok(s)
    }
}

enum Out {
    Sample(IMFSample),
    NeedInput,
    StreamChange,
}

fn process_output(mft: &IMFTransform, provides: bool, cb: u32) -> R<Out> {
    unsafe {
        let pre = if provides {
            None
        } else {
            let s = MFCreateSample().map_err(e("MFCreateSample"))?;
            let b = MFCreateMemoryBuffer(cb.max(4096)).map_err(e("MFCreateMemoryBuffer"))?;
            s.AddBuffer(&b).map_err(e("AddBuffer"))?;
            Some(s)
        };
        let mut odb = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: ManuallyDrop::new(pre),
            dwStatus: 0,
            pEvents: ManuallyDrop::new(None),
        }];
        let mut status = 0u32;
        let r = mft.ProcessOutput(0, &mut odb, &mut status);
        let sample = ManuallyDrop::take(&mut odb[0].pSample);
        let _events = ManuallyDrop::take(&mut odb[0].pEvents);
        match r {
            Ok(()) => sample.map(Out::Sample).ok_or_else(|| "ProcessOutput gave no sample".to_string()),
            Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(Out::NeedInput),
            Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => Ok(Out::StreamChange),
            Err(err) => Err(format!("ProcessOutput: {err}")),
        }
    }
}

// ---------------------------------------------------------------- video

pub struct VideoFrame {
    /// Seconds on the player timeline.
    pub pts: f64,
    pub width: u32,
    pub height: u32,
    /// Tightly packed planes: Y = width*height, UV = width*(height/2) (interleaved U,V).
    pub y: Vec<u8>,
    pub uv: Vec<u8>,
}

pub struct VideoDecoder {
    mft: IMFTransform,
    _dev: Option<(ID3D11Device, IMFDXGIDeviceManager)>,
    /// D3D manager accepted by the MFT.
    pub d3d: bool,
    /// Output samples really are GPU (DXGI) surfaces.
    pub hw_active: bool,
    provides: bool,
    cb: u32,
    buf_w: u32,
    buf_h: u32,
    disp_w: u32,
    disp_h: u32,
    stride: u32,
}

fn create_d3d_manager() -> R<(ID3D11Device, IMFDXGIDeviceManager)> {
    unsafe {
        let mut dev: Option<ID3D11Device> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )
        .map_err(e("D3D11CreateDevice"))?;
        let dev = dev.ok_or("no d3d11 device")?;
        if let Ok(mt) = dev.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        let mut token = 0u32;
        let mut mgr: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut token, &mut mgr).map_err(e("MFCreateDXGIDeviceManager"))?;
        let mgr = mgr.ok_or("no dxgi manager")?;
        mgr.ResetDevice(&dev, token).map_err(e("ResetDevice"))?;
        Ok((dev, mgr))
    }
}

impl VideoDecoder {
    pub fn new(hw: bool, width: u32, height: u32) -> R<VideoDecoder> {
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER).map_err(e("H264 MFT"))?;
            let mut dev = None;
            let mut d3d = false;
            if hw {
                match create_d3d_manager() {
                    Ok((device, mgr)) => {
                        let aware = mft
                            .GetAttributes()
                            .and_then(|a| a.GetUINT32(&MF_SA_D3D11_AWARE))
                            .unwrap_or(0)
                            != 0;
                        if aware {
                            match mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr.as_raw() as usize) {
                                Ok(()) => {
                                    d3d = true;
                                    dev = Some((device, mgr));
                                }
                                Err(err) => eprintln!("[player] SET_D3D_MANAGER failed ({err}); software decode"),
                            }
                        } else {
                            eprintln!("[player] H264 MFT is not D3D11 aware; software decode");
                        }
                    }
                    Err(err) => eprintln!("[player] D3D11 device failed ({err}); software decode"),
                }
            }
            if let Ok(a) = mft.GetAttributes() {
                // Let the decoder use all cores in software mode.
                let _ = a.SetUINT32(&MF_SA_MINIMUM_OUTPUT_SAMPLE_COUNT, 2);
            }
            let it = MFCreateMediaType().map_err(e("MFCreateMediaType"))?;
            it.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(e("major"))?;
            it.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(e("subtype"))?;
            if width > 0 && height > 0 {
                let _ = it.SetUINT64(&MF_MT_FRAME_SIZE, ((width as u64) << 32) | height as u64);
            }
            let _ = it.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
            mft.SetInputType(0, &it, 0).map_err(e("SetInputType"))?;
            let mut d = VideoDecoder {
                mft,
                _dev: dev,
                d3d,
                hw_active: false,
                provides: false,
                cb: 0,
                buf_w: width,
                buf_h: height,
                disp_w: width,
                disp_h: height,
                stride: width,
            };
            d.set_output_type()?;
            let _ = d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            let _ = d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            Ok(d)
        }
    }

    fn set_output_type(&mut self) -> R<()> {
        unsafe {
            let mut i = 0;
            loop {
                let t = self.mft.GetOutputAvailableType(0, i).map_err(e("GetOutputAvailableType (no NV12)"))?;
                if t.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFVideoFormat_NV12) {
                    self.mft.SetOutputType(0, &t, 0).map_err(e("SetOutputType"))?;
                    break;
                }
                i += 1;
            }
            let t = self.mft.GetOutputCurrentType(0).map_err(e("GetOutputCurrentType"))?;
            if let Ok(fs) = t.GetUINT64(&MF_MT_FRAME_SIZE) {
                self.buf_w = (fs >> 32) as u32;
                self.buf_h = fs as u32;
            }
            self.disp_w = self.buf_w;
            self.disp_h = self.buf_h;
            let mut area = MFVideoArea::default();
            let blob = std::slice::from_raw_parts_mut(
                &mut area as *mut MFVideoArea as *mut u8,
                std::mem::size_of::<MFVideoArea>(),
            );
            if t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, blob, None).is_ok() && area.Area.cx > 0 && area.Area.cy > 0 {
                self.disp_w = area.Area.cx as u32;
                self.disp_h = area.Area.cy as u32;
            }
            self.stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| (s as i32).unsigned_abs()).unwrap_or(self.buf_w);
            let info = self.mft.GetOutputStreamInfo(0).map_err(e("GetOutputStreamInfo"))?;
            self.provides = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32)
                != 0;
            self.cb = info.cbSize;
            Ok(())
        }
    }

    /// Feed one access unit (Annex-B). Returns false if the MFT refused it (drain output first).
    pub fn push(&mut self, data: &[u8], pts_s: f64, dur_s: f64, key: bool) -> R<bool> {
        let s = make_input_sample(data, (pts_s * 1e7) as i64, (dur_s * 1e7) as i64, key)?;
        unsafe {
            match self.mft.ProcessInput(0, &s, 0) {
                Ok(()) => Ok(true),
                Err(err) if err.code() == MF_E_NOTACCEPTING => Ok(false),
                Err(err) => Err(format!("ProcessInput: {err}")),
            }
        }
    }

    pub fn pull(&mut self) -> R<Option<VideoFrame>> {
        loop {
            match process_output(&self.mft, self.provides, self.cb)? {
                Out::NeedInput => return Ok(None),
                Out::StreamChange => {
                    self.set_output_type()?;
                    continue;
                }
                Out::Sample(s) => return self.read_frame(&s).map(Some),
            }
        }
    }

    fn read_frame(&mut self, s: &IMFSample) -> R<VideoFrame> {
        unsafe {
            let pts = s.GetSampleTime().unwrap_or(0) as f64 / 1e7;
            let buf = s.GetBufferByIndex(0).map_err(e("GetBufferByIndex"))?;
            self.hw_active = buf.cast::<IMFDXGIBuffer>().is_ok();
            let (w, h) = (self.disp_w & !1, self.disp_h & !1);
            let mut y = vec![0u8; (w * h) as usize];
            let mut uv = vec![0u8; (w * (h / 2)) as usize];
            let copy = |base: *const u8, pitch: usize, y: &mut [u8], uv: &mut [u8], plane_h: usize| {
                for r in 0..h as usize {
                    let src = std::slice::from_raw_parts(base.add(r * pitch), w as usize);
                    y[r * w as usize..(r + 1) * w as usize].copy_from_slice(src);
                }
                let uvb = base.add(pitch * plane_h);
                for r in 0..(h / 2) as usize {
                    let src = std::slice::from_raw_parts(uvb.add(r * pitch), w as usize);
                    uv[r * w as usize..(r + 1) * w as usize].copy_from_slice(src);
                }
            };
            if let Ok(b2) = buf.cast::<IMF2DBuffer>() {
                let mut p: *mut u8 = std::ptr::null_mut();
                let mut pitch = 0i32;
                b2.Lock2D(&mut p, &mut pitch).map_err(e("Lock2D"))?;
                // Y plane height inside the surface = coded (buffer) height.
                copy(p, pitch.unsigned_abs() as usize, &mut y, &mut uv, self.buf_h as usize);
                let _ = b2.Unlock2D();
            } else {
                let mut p: *mut u8 = std::ptr::null_mut();
                let mut len = 0u32;
                buf.Lock(&mut p, None, Some(&mut len)).map_err(e("Lock"))?;
                let pitch = self.stride.max(self.buf_w) as usize;
                if (len as usize) >= pitch * self.buf_h as usize * 3 / 2 {
                    copy(p, pitch, &mut y, &mut uv, self.buf_h as usize);
                }
                let _ = buf.Unlock();
            }
            Ok(VideoFrame { pts, width: w, height: h, y, uv })
        }
    }

    pub fn flush(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

// ---------------------------------------------------------------- audio

pub struct AudioDecoder {
    mft: IMFTransform,
    provides: bool,
    cb: u32,
    float: bool,
    pub channels: u32,
    pub rate: u32,
}

pub struct Pcm {
    pub pts: f64,
    pub channels: u32,
    pub rate: u32,
    /// Interleaved f32.
    pub data: Vec<f32>,
}

impl AudioDecoder {
    pub fn new(asc: &[u8], channels: u32, rate: u32) -> R<AudioDecoder> {
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&CLSID_MSAACDecMFT, None, CLSCTX_INPROC_SERVER).map_err(e("AAC MFT"))?;
            let it = MFCreateMediaType().map_err(e("MFCreateMediaType"))?;
            it.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(e("major"))?;
            it.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).map_err(e("subtype"))?;
            it.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels.max(1)).map_err(e("ch"))?;
            it.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate).map_err(e("rate"))?;
            it.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(e("bits"))?;
            it.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(e("payload"))?;
            it.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29).map_err(e("profile"))?;
            // HEAACWAVEINFO tail (12 bytes) + AudioSpecificConfig.
            let mut ud = vec![0u8; 12];
            ud[2] = 0xFE;
            ud.extend_from_slice(asc);
            it.SetBlob(&MF_MT_USER_DATA, &ud).map_err(e("user data"))?;
            mft.SetInputType(0, &it, 0).map_err(e("AAC SetInputType"))?;
            let mut chosen = None;
            let mut i = 0;
            while let Ok(t) = mft.GetOutputAvailableType(0, i) {
                let sub = t.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
                if sub == MFAudioFormat_Float {
                    chosen = Some((t, true));
                    break;
                }
                if sub == MFAudioFormat_PCM && chosen.is_none() && t.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(0) == 16 {
                    chosen = Some((t, false));
                }
                i += 1;
            }
            let (ot, float) = chosen.ok_or("AAC MFT: no float/PCM16 output")?;
            mft.SetOutputType(0, &ot, 0).map_err(e("AAC SetOutputType"))?;
            let channels = ot.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(channels);
            let rate = ot.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(rate);
            let info = mft.GetOutputStreamInfo(0).map_err(e("GetOutputStreamInfo"))?;
            let provides = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32)
                != 0;
            let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            Ok(AudioDecoder { mft, provides, cb: info.cbSize.max(8192 * 4), float, channels, rate })
        }
    }

    pub fn decode(&mut self, data: &[u8], pts_s: f64, dur_s: f64, out: &mut Vec<Pcm>) -> R<()> {
        let s = make_input_sample(data, (pts_s * 1e7) as i64, (dur_s * 1e7) as i64, true)?;
        unsafe {
            let mut fed = false;
            for _ in 0..4 {
                match self.mft.ProcessInput(0, &s, 0) {
                    Ok(()) => {
                        fed = true;
                        break;
                    }
                    Err(err) if err.code() == MF_E_NOTACCEPTING => self.drain_into(out)?,
                    Err(err) => return Err(format!("AAC ProcessInput: {err}")),
                }
            }
            if !fed {
                return Err("AAC MFT not accepting".into());
            }
        }
        self.drain_into(out)
    }

    fn drain_into(&mut self, out: &mut Vec<Pcm>) -> R<()> {
        loop {
            match process_output(&self.mft, self.provides, self.cb)? {
                Out::NeedInput => return Ok(()),
                Out::StreamChange => unsafe {
                    let t = self.mft.GetOutputAvailableType(0, 0).map_err(e("AAC type"))?;
                    self.mft.SetOutputType(0, &t, 0).map_err(e("AAC SetOutputType"))?;
                    self.float = t.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFAudioFormat_Float);
                    self.channels = t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(self.channels);
                    self.rate = t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(self.rate);
                },
                Out::Sample(s) => unsafe {
                    let pts = s.GetSampleTime().unwrap_or(0) as f64 / 1e7;
                    let buf = s.ConvertToContiguousBuffer().map_err(e("contig"))?;
                    let mut p: *mut u8 = std::ptr::null_mut();
                    let mut len = 0u32;
                    buf.Lock(&mut p, None, Some(&mut len)).map_err(e("Lock"))?;
                    let bytes = std::slice::from_raw_parts(p, len as usize);
                    let data: Vec<f32> = if self.float {
                        bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
                    } else {
                        bytes.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect()
                    };
                    let _ = buf.Unlock();
                    out.push(Pcm { pts, channels: self.channels, rate: self.rate, data });
                },
            }
        }
    }

    pub fn flush(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

#[allow(dead_code)]
fn guid_name(g: &GUID) -> String {
    format!("{g:?}")
}
