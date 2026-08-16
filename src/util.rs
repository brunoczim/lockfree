use std::ptr::NonNull;

use crate::{cell::UnsafeCell, sync::atomic::AtomicPtr};

pub fn box_as_non_null<T>(boxed: &Box<T>) -> NonNull<T> {
    NonNull::from(&**boxed)
}

#[cfg(feature = "loom")]
pub fn atomic_ptr_with_mut<T, F, U>(ptr: &mut AtomicPtr<T>, f: F) -> U
where
    F: FnOnce(&mut *mut T) -> U,
{
    ptr.with_mut(f)
}

#[cfg(not(feature = "loom"))]
pub fn atomic_ptr_with_mut<T, F, U>(ptr: &mut AtomicPtr<T>, f: F) -> U
where
    F: FnOnce(&mut *mut T) -> U,
{
    f(ptr.get_mut())
}

#[cfg(feature = "loom")]
pub fn unsafe_cell_with_mut<T, F, U>(cell: &mut UnsafeCell<T>, f: F) -> U
where
    F: FnOnce(&mut T) -> U,
{
    cell.with_mut(|ptr| unsafe { f(&mut *ptr) })
}

#[cfg(not(feature = "loom"))]
pub fn unsafe_cell_with_mut<T, F, U>(cell: &mut UnsafeCell<T>, f: F) -> U
where
    F: FnOnce(&mut T) -> U,
{
    f(cell.get_mut())
}
