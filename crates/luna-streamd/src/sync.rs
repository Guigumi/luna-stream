//! Lock de `std::sync::Mutex` tolerante a envenenamento.

use std::sync::{Mutex, MutexGuard};

/// Um panic numa thread que segurava o mutex não deve derrubar o daemon inteiro:
/// o dado protegido não fica corrompido (só o guard), então recuperamos o guard.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
