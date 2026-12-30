//! Recibe lo que se arrastra desde el Explorador, el escritorio o el menú Inicio.

use std::cell::{Cell, RefCell};

use slopuify::pins;
use windows::{
    Win32::{
        Foundation::{HWND, POINTL, RECT},
        System::{Com::IDataObject, Ole::*, SystemServices::*},
        UI::Shell::{SIATTRIBFLAGS_AND, SIGDN_FILESYSPATH},
    },
    core::{Ref, Result, implement},
};

use super::{
    apps,
    ui::{Event, push},
};

thread_local! {
    static DROPPED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Dónde está la papelera del dock, en la pantalla.
    static BIN: Cell<Option<RECT>> = const { Cell::new(None) };
    /// Lo que se está arrastrando son archivos que se pueden tirar.
    static DISPOSABLE: Cell<bool> = const { Cell::new(false) };
}

pub fn set_bin(place: Option<RECT>) {
    BIN.set(place);
}

/// Si, al soltarlo ahí, va a la papelera.
fn on_bin(at: &POINTL) -> bool {
    DISPOSABLE.get()
        && BIN
            .get()
            .is_some_and(|r| (r.left..r.right).contains(&at.x) && (r.top..r.bottom).contains(&at.y))
}

/// Archivos y carpetas del disco. Una app instalada no: borrarla sería desinstalarla.
fn is_disposable(data: &IDataObject) -> bool {
    let wanted = SFGAO_FILESYSTEM | SFGAO_CANDELETE;
    // SAFETY: `data` es válido mientras dura el arrastre. Aquí, que no tenga todos los
    // atributos no es un error: vienen los que sí.
    pins::dragged(data)
        .and_then(|items| unsafe { items.GetAttributes(SIATTRIBFLAGS_AND, wanted) })
        .is_ok_and(|has| has.contains(wanted))
}

fn files(data: &IDataObject) -> Vec<String> {
    let Ok(items) = pins::dragged(data) else {
        return Vec::new();
    };
    // SAFETY: Windows cede cada cadena y `take` la libera.
    unsafe {
        (0..items.GetCount().unwrap_or(0))
            .filter_map(|i| {
                let path = items.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH);
                Some(pins::take(path.ok()?))
            })
            .collect()
    }
}

/// Lo último que se ha soltado.
pub fn take_dropped() -> Vec<String> {
    DROPPED.take()
}

#[implement(IDropTarget)]
struct Target;

pub fn target() -> IDropTarget {
    Target.into()
}

/// Windows retira el registro al destruir la ventana si se llama a `forget`.
pub fn listen(hwnd: HWND) -> Result<()> {
    // SAFETY: OLE está iniciado en este hilo y la ventana es suya.
    unsafe { RegisterDragDrop(hwnd, &target()) }
}

pub fn forget(hwnd: HWND) {
    // SAFETY: si no estaba registrada, solo falla.
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

/// «Enlace»: el cursor indica que no se mueve ni se copia el archivo.
fn accept(at: &POINTL, effect: *mut DROPEFFECT) {
    let bin = on_bin(at);
    let wanted = if bin {
        [DROPEFFECT_MOVE, DROPEFFECT_COPY, DROPEFFECT_LINK]
    } else {
        [DROPEFFECT_LINK, DROPEFFECT_COPY, DROPEFFECT_NONE]
    };
    // SAFETY: Windows garantiza el puntero durante la llamada.
    unsafe {
        *effect = wanted
            .into_iter()
            .find(|e| (*effect).contains(*e))
            .unwrap_or(DROPEFFECT_NONE)
    };
    push(Event::DragOver(at.x as f32, at.y as f32, bin));
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        DISPOSABLE.set(data.as_ref().is_some_and(is_disposable));
        accept(at, effect);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        accept(at, effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        push(Event::DragLeave);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        if on_bin(at) {
            apps::recycle(data.as_ref().map(files).unwrap_or_default());
            // Ya lo quitamos nosotros: con «mover», el Explorador lo borraría también.
            // SAFETY: Windows garantiza el puntero durante la llamada.
            unsafe { *effect = DROPEFFECT_NONE };
            push(Event::DragLeave);
            return Ok(());
        }
        accept(at, effect);
        let targets = data.as_ref().map(pins::from_drop).unwrap_or_default();
        DROPPED.set(targets);
        push(Event::Dropped);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::BHID_DataObject;

    /// El mismo objeto que entrega el Explorador al arrastrar.
    fn drop_on_dock(target_name: &str) -> (Vec<String>, DROPEFFECT) {
        // SAFETY: COM iniciado en este hilo; todo lo demás es local.
        unsafe {
            let _ = OleInitialize(None);
            let data: IDataObject = pins::item(target_name)
                .unwrap()
                .BindToHandler(None, &BHID_DataObject)
                .unwrap();
            let mut effect = DROPEFFECT_LINK | DROPEFFECT_COPY;
            let at = POINTL { x: 5, y: 5 };
            target()
                .Drop(&data, MODIFIERKEYS_FLAGS(0), at, &mut effect)
                .unwrap();
            (take_dropped(), effect)
        }
    }

    #[test]
    fn only_files_can_be_thrown_away() {
        // SAFETY: COM iniciado en este hilo.
        let _ = unsafe { OleInitialize(None) };
        let data = |name: &str| -> IDataObject {
            let item = pins::item(name).unwrap();
            // SAFETY: ídem.
            unsafe { item.BindToHandler(None, &BHID_DataObject) }.unwrap()
        };
        let file = std::env::temp_dir().join("slopuify-prueba-arrastre.txt");
        std::fs::write(&file, "").unwrap();
        let path = file.to_string_lossy().into_owned();
        let dragged = data(&path);
        assert!(is_disposable(&dragged));
        assert_eq!(files(&dragged).len(), 1);
        assert!(!is_disposable(&data(
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"
        )));

        // Encima de la papelera se mueve; al lado, se ancla.
        set_bin(Some(RECT {
            left: 100,
            top: 0,
            right: 160,
            bottom: 60,
        }));
        DISPOSABLE.set(true);
        for (x, wanted) in [(120, DROPEFFECT_MOVE), (50, DROPEFFECT_LINK)] {
            let mut effect = DROPEFFECT_MOVE | DROPEFFECT_LINK | DROPEFFECT_COPY;
            accept(&POINTL { x, y: 20 }, &mut effect);
            assert_eq!(effect, wanted);
        }
        set_bin(None);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn accepts_installed_apps_programs_and_folders() {
        let settings =
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        for (from, saved) in [
            (settings, settings),
            (
                r"C:\Windows\System32\winver.exe",
                r"C:\Windows\System32\winver.exe",
            ),
            (r"C:\Windows", r"C:\Windows"),
        ] {
            let (targets, effect) = drop_on_dock(from);
            assert_eq!(targets, [saved]);
            assert_eq!(effect, DROPEFFECT_LINK);
        }
    }
}
