//! Las apps del dock: su icono, si están abiertas y cómo traerlas al frente.

use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::{
            EnhancedStorage::PKEY_AppUserModel_ID, Packaging::Appx::GetApplicationUserModelId,
        },
        System::{
            Com::{
                CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            Threading::*,
        },
        UI::{
            Input::KeyboardAndMouse::*,
            Shell::{PropertiesSystem::*, *},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, PWSTR, Result, w},
};

use slopuify::{pins, session};

use super::ui::{Event, push};

pub struct App {
    pub name: String,
    /// `None` en las piezas propias, que se dibujan a mano.
    pub icon: Option<Pixels>,
    pub own: Option<Own>,
    /// Lo que se guarda en la lista del usuario y lo que se abre.
    pub target: String,
    exe: String,
}

/// Los iconos que no son apps.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Own {
    Start,
    Search,
    Power,
    Bin,
}

/// Imagen BGRA con alfa premultiplicado.
pub struct Pixels {
    pub size: u32,
    pub data: Vec<u8>,
}

/// Tamaño al que se piden los iconos: de sobra para el dock ampliado.
const ICON_PX: i32 = 160;
/// La carpeta virtual de la papelera.
const BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

impl App {
    pub fn load(target: &str) -> Result<Self> {
        let item = pins::item(target)?;
        let icon = icon(&item, ICON_PX)?;
        let program = pins::program(&item);
        // De una ruta suelta, el programa es ella misma.
        let program = if program.is_empty() { target } else { &program };
        let mut exe = file_name(program);
        if !exe.ends_with(".exe") {
            exe.clear();
        }
        Ok(Self {
            name: pins::name(&item)?.trim_end_matches(".exe").into(),
            icon: Some(icon),
            own: None,
            target: target.into(),
            exe,
        })
    }

    pub fn own(own: Own) -> Self {
        let name = match own {
            Own::Start => "Inicio",
            Own::Search => "Buscar",
            Own::Power => "Apagar",
            Own::Bin => "Papelera",
        };
        Self {
            name: name.into(),
            icon: match own {
                // La de verdad: cambia según esté vacía o llena.
                Own::Bin => Self::load(BIN).ok().and_then(|app| app.icon),
                _ => None,
            },
            own: Some(own),
            // No puede ser una app: los identificadores de Windows no llevan espacios.
            target: format!("slopuify {name}"),
            exe: String::new(),
        }
    }

    /// La ventana dice ser de esta app.
    pub fn is(&self, w: &Window) -> bool {
        pins::same(&w.id, &self.target) || pins::same(&w.path, &self.target)
    }

    /// La ventana la abre el mismo programa.
    pub fn runs(&self, w: &Window) -> bool {
        !self.exe.is_empty() && file_name(&w.path) == self.exe
    }

    pub fn launch(&self) {
        // Las direcciones `shell:` las abre el Explorador; las rutas, su programa.
        let path = HSTRING::from(pins::address(&self.target));
        // SAFETY: los textos viven durante la llamada.
        unsafe { ShellExecuteW(None, w!("open"), &path, None, None, SW_SHOWNORMAL) };
    }

    /// Abre la app, la trae al frente, alterna entre sus ventanas o minimiza la única.
    /// Devuelve si la está abriendo de cero.
    pub fn activate(&self, windows: &[HWND]) -> bool {
        if let Some(own) = self.own {
            own.press();
            return false;
        }
        match windows {
            [] => {
                self.launch();
                return true;
            }
            [one] if front() == *one => minimize(*one),
            // Van de delante atrás: la última es la que lleva más tiempo sin verse.
            [.., last] if windows.contains(&front()) => bring(*last),
            [first, ..] => bring(*first),
        }
        false
    }
}

impl Own {
    pub fn press(self) {
        match self {
            Self::Start => press_with_win(None),
            Self::Search => push(Event::ToggleSearch),
            Self::Power => push(Event::Power),
            Self::Bin => open_bin(),
        }
    }
}

pub fn bring(hwnd: HWND) {
    // SAFETY: un hwnd caducado solo hace fallar la llamada.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

fn minimize(hwnd: HWND) {
    // SAFETY: un hwnd caducado solo hace fallar la llamada.
    unsafe {
        let _ = ShowWindow(hwnd, SW_MINIMIZE);
    }
}

pub fn close(hwnd: HWND) {
    // SAFETY: un hwnd caducado solo hace fallar la llamada. La app decide si pregunta.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Pulsa la tecla Windows, sola o con una letra: así se abren los paneles del sistema
/// (Win+A, red y volumen; Win+N, notificaciones; Win+S, el buscador) aunque la barra no esté.
pub fn press_with_win(letter: Option<u8>) {
    if super::ui::offscreen() {
        return;
    }
    let mut keys = vec![key(VK_LWIN, false)];
    if let Some(l) = letter {
        let l = VIRTUAL_KEY(l as u16);
        keys.extend([key(l, false), key(l, true)]);
    }
    keys.push(key(VK_LWIN, true));
    send(&keys);
}

/// Para cerrar un panel del sistema que tenga el foco.
pub fn press_escape() {
    if !super::ui::offscreen() {
        send(&[key(VK_ESCAPE, false), key(VK_ESCAPE, true)]);
    }
}

/// Cada pulsación lleva su suelta en el mismo envío.
fn send(keys: &[INPUT]) {
    // SAFETY: la lista vive durante la llamada.
    unsafe { SendInput(keys, size_of::<INPUT>() as i32) };
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    }
}

/// Los primeros iconos que el usuario tiene en su escritorio.
pub fn on_desktop(count: usize) -> Vec<App> {
    let mut found = Vec::new();
    for folder in [&FOLDERID_Desktop, &FOLDERID_PublicDesktop] {
        // SAFETY: Windows cede la cadena, y se libera tras copiarla.
        let path = unsafe {
            let Ok(path) = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) else {
                continue;
            };
            let text = path.to_string();
            CoTaskMemFree(Some(path.0.cast()));
            text
        };
        let files = path.ok().and_then(|p| std::fs::read_dir(p).ok());
        let files = files.into_iter().flatten().flatten();
        found.extend(files.map(|f| f.path().to_string_lossy().into_owned()));
    }
    // El único que Windows deja siempre ahí, y oculto.
    found.retain(|f| file_name(f) != "desktop.ini");
    found.sort_by_key(|f| file_name(f));
    let apps = found.iter().filter_map(|f| App::load(f).ok());
    apps.take(count).collect()
}

/// El icono de una app guardada, a unos `side` píxeles.
pub fn icon_of(target: &str, side: i32) -> Result<Pixels> {
    icon(&pins::item(target)?, side)
}

fn icon(item: &IShellItem2, side: i32) -> Result<Pixels> {
    let images: IShellItemImageFactory = windows::core::Interface::cast(item)?;
    let size = SIZE { cx: side, cy: side };
    // SAFETY: el mapa de bits es nuestro y se libera tras copiarlo.
    unsafe {
        let bitmap = images.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
        let icon = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        Ok(icon)
    }
}

pub fn open_bin() {
    if super::ui::offscreen() {
        return;
    }
    let path = HSTRING::from(pins::address(BIN));
    // SAFETY: los textos viven durante la llamada.
    unsafe { ShellExecuteW(None, w!("open"), &path, None, None, SW_SHOWNORMAL) };
}

/// Si hay algo en la papelera.
pub fn bin_is_full() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` declara su tamaño.
    let read = unsafe { SHQueryRecycleBinW(None, &mut info) };
    read.is_ok() && info.i64NumItems > 0
}

/// Vacía la papelera. Windows pregunta antes, enseña el progreso y puede tardar: aparte,
/// para que el dock siga vivo.
pub fn empty_bin() {
    if super::ui::offscreen() {
        eprintln!("prueba: vaciar la papelera");
        return;
    }
    with_com(|| {
        // SAFETY: sin punteros.
        let _ = unsafe { SHEmptyRecycleBinW(None, None, 0) };
        session::bin_changed();
    });
}

/// Manda archivos a la papelera, con la ventana de progreso y los avisos de Windows.
pub fn recycle(files: Vec<String>) {
    if super::ui::offscreen() {
        eprintln!("prueba: a la papelera {files:?}");
        return;
    }
    with_com(move || {
        // Si algo no se puede borrar, Windows ya lo ha dicho en pantalla.
        let _ = recycle_now(&files);
        session::bin_changed();
    });
}

fn recycle_now(files: &[String]) -> Result<()> {
    // SAFETY: COM está iniciado en este hilo.
    unsafe {
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        // Si no cabe en la papelera, pregunta antes de borrarlo del todo.
        work.SetOperationFlags(
            FOF_ALLOWUNDO | FOF_WANTNUKEWARNING | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE,
        )?;
        for file in files {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file), None)?;
            work.DeleteItem(&item, None)?;
        }
        work.PerformOperations()
    }
}

/// Hace algo en otro hilo con COM iniciado: puede tardar o abrir ventanas de Windows.
pub fn with_com(work: impl FnOnce() + Send + 'static) {
    std::thread::spawn(|| {
        // SAFETY: COM se inicia y se cierra en este hilo.
        unsafe {
            let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            work();
            if started.is_ok() {
                CoUninitialize();
            }
        }
    });
}

/// La carpeta de Windows con todas las apps instaladas, para arrastrarlas al dock.
pub fn open_catalog() {
    // SAFETY: textos estáticos.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("shell:AppsFolder"),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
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

fn file_name(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

pub struct Window {
    pub hwnd: HWND,
    /// Identificador de la app; vacío si no tiene.
    id: String,
    /// Ruta completa del programa; vacía si no nos deja verla.
    path: String,
}

impl Window {
    /// Por dónde buscar su nombre y su icono, de mejor a peor.
    pub fn identities(&self) -> Vec<&str> {
        [&self.id, &self.path]
            .into_iter()
            .filter(|t| !t.is_empty())
            .map(String::as_str)
            .collect()
    }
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
                // Los diálogos no cuentan aparte de la ventana que los abre.
                && (ex & WS_EX_APPWINDOW.0 != 0
                    || GetWindow(hwnd, GW_OWNER).is_err())
                && GetWindowTextLengthW(hwnd) > 0
                && !cloaked(hwnd)
            {
                let (path, package) = process(hwnd);
                let id = Some(app_id(hwnd))
                    .filter(|id| !id.is_empty())
                    .unwrap_or(package);
                (*(list.0 as *mut Vec<Window>)).push(Window { hwnd, id, path });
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

/// Si alguna ventana pisa esa zona. Se pregunta varias veces por segundo: lo que más
/// descarta va primero, y no se abre ningún proceso.
pub fn any_over(area: RECT) -> bool {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // Lo que se ve pero no se puede tocar son capas de otros programas, no ventanas.
        let ghost = WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        // SAFETY: `found` apunta a la pareja de abajo mientras dura EnumWindows.
        unsafe {
            let (area, over) = &mut *(found.0 as *mut (RECT, bool));
            if !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & ghost.0 != 0
                || GetWindowTextLengthW(hwnd) == 0
            {
                return true.into();
            }
            let r = frame(hwnd);
            let apart = r.right <= area.left
                || r.left >= area.right
                || r.bottom <= area.top
                || r.top >= area.bottom;
            *over = !apart
                && !cloaked(hwnd)
                && !["Progman", "WorkerW", "SlopuifyEscena"].contains(&class(hwnd).as_str());
            // Con una basta.
            (!*over).into()
        }
    }
    let mut found = (area, false);
    // SAFETY: ver `each`. Parar antes de tiempo también cuenta como error.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
    found.1
}

/// Lo que se ve de una ventana: sin el marco invisible que Windows le deja alrededor.
fn frame(hwnd: HWND) -> RECT {
    use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    let mut r = RECT::default();
    // SAFETY: el puntero y el tamaño describen el mismo RECT.
    unsafe {
        let size = size_of::<RECT>() as u32;
        let out = (&raw mut r).cast();
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, out, size).is_err() {
            let _ = GetWindowRect(hwnd, &mut r);
        }
    }
    r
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

/// El sistema la tiene oculta, aunque diga ser visible.
pub fn cloaked(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut v = 0u32;
    // SAFETY: el puntero y el tamaño describen el mismo u32.
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut v).cast(), 4) };
    v != 0
}

/// El nombre del programa que la ha abierto, en minúsculas.
pub fn program(hwnd: HWND) -> String {
    file_name(&process(hwnd).0)
}

fn app_id(hwnd: HWND) -> String {
    // SAFETY: consultas de solo lectura.
    unsafe {
        SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd)
            .and_then(|s| s.GetValue(&PKEY_AppUserModel_ID))
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}

/// Ruta del programa y, si viene de un paquete de la Store, su identificador.
fn process(hwnd: HWND) -> (String, String) {
    let mut b = [0u16; 512];
    let mut pid = 0;
    // SAFETY: los búferes declaran su tamaño y el proceso se cierra siempre.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Default::default();
        };
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let path = match ok {
            Ok(()) => String::from_utf16_lossy(&b[..n as usize]),
            Err(_) => String::new(),
        };
        n = b.len() as u32;
        let found = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let id = if found.is_ok() && n > 0 {
            String::from_utf16_lossy(&b[..n as usize - 1])
        } else {
            String::new()
        };
        let _ = CloseHandle(p);
        (path, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deja un archivo de prueba en la papelera de verdad: solo a mano, con `--ignored`.
    #[test]
    #[ignore]
    fn files_go_to_the_bin() {
        let file = std::env::temp_dir().join("slopuify-prueba-papelera.txt");
        std::fs::write(&file, "prueba").unwrap();
        // SAFETY: una vez, en el hilo de la prueba.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        recycle_now(&[file.to_string_lossy().into_owned()]).unwrap();
        assert!(!file.exists());
    }
}
