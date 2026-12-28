//! Las apps del dock: su icono, si están abiertas y cómo traerlas al frente.

use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::EnhancedStorage::PKEY_AppUserModel_ID,
        System::Threading::*,
        UI::{
            Shell::{PropertiesSystem::*, *},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, GUID, HSTRING, PWSTR, Result, w},
};

/// Candidatas; las que no estén instaladas se saltan.
const CANDIDATES: [&str; 11] = [
    "Microsoft.Windows.Explorer",
    "Chrome",
    "MSEdge",
    "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
    "dev.warp.Warp",
    "Claude_pzs8sxrjxfjjc!Claude",
    "com.squirrel.Discord.Discord",
    r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Steam\Steam.exe",
    "Microsoft.Office.WINWORD.EXE.15",
    "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
    "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
];

/// `System.Link.TargetParsingPath`: el `.exe` al que apunta la app.
const TARGET_PATH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};

pub struct App {
    pub name: String,
    pub icon: Pixels,
    id: String,
    exe: String,
}

/// Imagen BGRA con alfa premultiplicado.
pub struct Pixels {
    pub size: u32,
    pub data: Vec<u8>,
}

pub fn installed(icon_px: i32) -> Vec<App> {
    CANDIDATES
        .iter()
        .filter_map(|id| load(id, icon_px).ok())
        .collect()
}

fn load(id: &str, icon_px: i32) -> Result<App> {
    // SAFETY: COM está iniciado en este hilo; cada recurso se libera tras usarlo.
    unsafe {
        let path = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
        let item: IShellItem2 = SHCreateItemFromParsingName(&path, None)?;
        let name = take(item.GetDisplayName(SIGDN_NORMALDISPLAY)?);
        let exe = item
            .GetString(&TARGET_PATH)
            .map(|s| take(s))
            .unwrap_or_default();
        let images: IShellItemImageFactory = windows::core::Interface::cast(&item)?;
        let size = SIZE {
            cx: icon_px,
            cy: icon_px,
        };
        let bitmap = images.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
        let icon = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        Ok(App {
            name,
            icon,
            id: id.to_lowercase(),
            exe: file_name(&exe),
        })
    }
}

unsafe fn pixels(bitmap: HBITMAP) -> Pixels {
    // SAFETY: el búfer tiene el tamaño que declara la cabecera.
    unsafe {
        let mut b = BITMAP::default();
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut b).cast()),
        );
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = b.bmWidth;
        info.bmiHeader.biHeight = -b.bmHeight; // negativo: de arriba abajo
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut data = vec![0u8; (b.bmWidth * b.bmHeight * 4) as usize];
        let dc = GetDC(None);
        GetDIBits(
            dc,
            bitmap,
            0,
            b.bmHeight as u32,
            Some(data.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        // Algunas apps dan el color sin multiplicar por la opacidad: se vería un borde
        // dentado. Se nota porque algún color supera a su propia opacidad.
        if data
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3].iter().any(|&c| c > p[3]))
        {
            for p in data.as_chunks_mut::<4>().0 {
                let alpha = p[3] as u16;
                for c in &mut p[..3] {
                    *c = (*c as u16 * alpha / 255) as u8;
                }
            }
        }
        Pixels {
            size: b.bmWidth as u32,
            data,
        }
    }
}

unsafe fn take(s: PWSTR) -> String {
    // SAFETY: Windows nos cede la cadena; se copia y se libera.
    unsafe {
        let text = s.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(s.0.cast()));
        text
    }
}

fn file_name(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

pub struct Window {
    pub hwnd: HWND,
    id: String,
    exe: String,
}

impl Pixels {
    /// La misma imagen impresa en una sola tinta, de `ink` a `paper` según la luz.
    pub fn printed(&self, ink: [u8; 3], paper: [u8; 3]) -> Self {
        let mut data = self.data.clone();
        for [b, g, r, a] in data.as_chunks_mut::<4>().0 {
            // Colores y opacidad van multiplicados; aquí todo se mantiene así.
            let light = (*r as f32 * 0.30 + *g as f32 * 0.59 + *b as f32 * 0.11) / 255.0;
            let alpha = *a as f32 / 255.0;
            for (channel, i) in [(r, 0), (g, 1), (b, 2)] {
                let v = ink[i] as f32 * (alpha - light) + paper[i] as f32 * light;
                *channel = v.clamp(0.0, *a as f32) as u8;
            }
        }
        Self {
            size: self.size,
            data,
        }
    }
}

impl App {
    pub fn window<'a>(&self, open: &'a [Window]) -> Option<&'a Window> {
        open.iter().find(|w| self.matches(w))
    }

    fn matches(&self, w: &Window) -> bool {
        (!w.id.is_empty() && w.id == self.id) || (!self.exe.is_empty() && w.exe == self.exe)
    }

    /// Si la ventana `hwnd` es de esta app.
    pub fn owns(&self, open: &[Window], hwnd: HWND) -> bool {
        open.iter().any(|w| w.hwnd == hwnd && self.matches(w))
    }

    /// Abre la app, la trae al frente o la minimiza si ya lo estaba.
    pub fn activate(&self) -> bool {
        let open = open_windows();
        // SAFETY: un hwnd caducado solo hace fallar la llamada.
        unsafe {
            match self.window(&open) {
                Some(w) if front() == w.hwnd => {
                    let _ = ShowWindow(w.hwnd, SW_MINIMIZE);
                    false
                }
                Some(w) => {
                    if IsIconic(w.hwnd).as_bool() {
                        let _ = ShowWindow(w.hwnd, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(w.hwnd);
                    false
                }
                None => {
                    let path = HSTRING::from(format!(r"shell:AppsFolder\{}", self.id));
                    ShellExecuteW(None, w!("open"), &path, None, None, SW_SHOWNORMAL);
                    true
                }
            }
        }
    }
}

pub fn front() -> HWND {
    // SAFETY: sin parámetros.
    unsafe { GetForegroundWindow() }
}

/// Ventanas de verdad: visibles, con título y no ocultas por el sistema.
pub fn open_windows() -> Vec<Window> {
    unsafe extern "system" fn each(hwnd: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` apunta al Vec de abajo mientras dura EnumWindows.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if IsWindowVisible(hwnd).as_bool()
                && ex & WS_EX_TOOLWINDOW.0 == 0
                && GetWindowTextLengthW(hwnd) > 0
                && !cloaked(hwnd)
            {
                (*(list.0 as *mut Vec<Window>)).push(Window {
                    hwnd,
                    id: app_id(hwnd),
                    exe: exe(hwnd),
                });
            }
        }
        true.into()
    }
    let mut list: Vec<Window> = Vec::new();
    // SAFETY: ver `each`.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut list as isize)) };
    // El Escritorio también es una ventana del Explorador; no cuenta como abierta.
    list.retain(|w| class(w.hwnd) != "Progman");
    list
}

pub fn class(hwnd: HWND) -> String {
    let mut b = [0u16; 128];
    // SAFETY: el búfer declara su tamaño.
    let n = unsafe { GetClassNameW(hwnd, &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

pub fn title(hwnd: HWND) -> String {
    let mut b = [0u16; 256];
    // SAFETY: el búfer declara su tamaño.
    let n = unsafe { GetWindowTextW(hwnd, &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

fn cloaked(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut v = 0u32;
    // SAFETY: el puntero y el tamaño describen el mismo u32.
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut v).cast(), 4) };
    v != 0
}

fn app_id(hwnd: HWND) -> String {
    // SAFETY: consultas de solo lectura.
    unsafe {
        SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd)
            .and_then(|s| s.GetValue(&PKEY_AppUserModel_ID))
            .map(|v| v.to_string().to_lowercase())
            .unwrap_or_default()
    }
}

fn exe(hwnd: HWND) -> String {
    // SAFETY: el proceso se cierra siempre tras consultarlo.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut b = [0u16; 512];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        if ok.is_ok() {
            file_name(&String::from_utf16_lossy(&b[..n as usize]))
        } else {
            String::new()
        }
    }
}
