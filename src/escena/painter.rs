//! El hilo que pone los colores de Windows, encargo a encargo.

use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};

/// Lo que se espera por si llega otro encargo que deje este sin sentido.
const PAUSE: Duration = Duration::from_millis(250);

/// Atiende encargos numerados hasta que nadie pueda mandar más. Un fallo no lo para: el
/// siguiente tema tiene que poder ponerse igual.
pub fn work<T>(
    inbox: Receiver<(usize, T)>,
    mut paint: impl FnMut(&T) -> Result<(), String>,
    mut done: impl FnMut(usize),
) {
    while let Ok((mut number, mut order)) = inbox.recv() {
        std::thread::sleep(PAUSE);
        // Si se ha cambiado varias veces de tema, solo importa el último.
        loop {
            match inbox.try_recv() {
                Ok(newer) => (number, order) = newer,
                Err(TryRecvError::Empty) => break,
                // Se está cerrando: pintar para despintar enseguida sería un parpadeo.
                Err(TryRecvError::Disconnected) => return,
            }
        }
        // La escena funciona igual; solo faltan los colores de Windows.
        if let Err(why) = paint(&order) {
            eprintln!("colores de Windows: {why}");
        }
        done(number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, sync::mpsc::channel, thread};

    /// Antes, un fallo cerraba el hilo y el siguiente cambio de tema tiraba la escena.
    #[test]
    fn a_failure_does_not_stop_the_next_theme() {
        let (orders, inbox) = channel();
        let sender = thread::spawn(move || {
            for number in 1..=2 {
                orders.send((number, number)).unwrap();
                thread::sleep(PAUSE * 2);
            }
        });
        let finished = RefCell::new(Vec::new());
        work(
            inbox,
            |order| {
                if *order == 1 {
                    Err("no".into())
                } else {
                    Ok(())
                }
            },
            |number| finished.borrow_mut().push(number),
        );
        sender.join().unwrap();
        assert_eq!(finished.into_inner(), [1, 2]);
    }

    #[test]
    fn only_the_last_of_a_burst_is_painted() {
        let (orders, inbox) = channel();
        for number in 1..=5 {
            orders.send((number, ())).unwrap();
        }
        let sender = thread::spawn(move || {
            thread::sleep(PAUSE * 2);
            drop(orders);
        });
        let mut painted = 0;
        let mut finished = Vec::new();
        work(
            inbox,
            |()| {
                painted += 1;
                Ok(())
            },
            |number| finished.push(number),
        );
        sender.join().unwrap();
        assert_eq!((painted, finished), (1, vec![5]));
    }
}
