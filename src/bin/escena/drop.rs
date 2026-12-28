//! Recibe lo que se arrastra desde el Explorador, el escritorio o el menú Inicio.

use std::cell::RefCell;

use slopuify::pins;
use windows::{
    Win32::{
        Foundation::{HWND, POINTL},
        System::{Com::IDataObject, Ole::*, SystemServices::MODIFIERKEYS_FLAGS},
    },
    core::{Ref, Result, implement},
};

use crate::ui::{Event, push};

thread_local! {
    static DROPPED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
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
    // SAFETY: Windows garantiza el puntero durante la llamada.
    unsafe {
        *effect = [DROPEFFECT_LINK, DROPEFFECT_COPY]
            .into_iter()
            .find(|e| (*effect).contains(*e))
            .unwrap_or(DROPEFFECT_NONE)
    };
    push(Event::DragOver(at.x as f32, at.y as f32));
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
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
