use std::{
    alloc::handle_alloc_error,
    fmt,
    mem,
    ops::{Deref, DerefMut},
    ptr::NonNull,
};

use crate::{
    alloc::{Layout, alloc, dealloc},
    cell::UnsafeCell,
    sync::atomic::AtomicPtr,
};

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
pub fn unsafe_cell_with_get<T, F, U>(cell: &UnsafeCell<T>, f: F) -> U
where
    F: FnOnce(*mut T) -> U,
{
    cell.get_mut().with(f)
}

#[cfg(not(feature = "loom"))]
pub fn unsafe_cell_with_get<T, F, U>(cell: &UnsafeCell<T>, f: F) -> U
where
    F: FnOnce(*mut T) -> U,
{
    f(cell.get())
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

pub struct LocalBox<T> {
    ptr: NonNull<T>,
}

impl<T> LocalBox<T> {
    pub fn new(data: T) -> Self {
        unsafe {
            let layout = Layout::new::<T>();
            let Some(non_null) = NonNull::new(alloc(layout)) else {
                handle_alloc_error(layout)
            };
            let ptr = non_null.cast();
            ptr.write(data);
            Self { ptr }
        }
    }

    pub fn forget(this: Self) {
        mem::forget(this);
    }

    pub fn as_non_null(this: &Self) -> NonNull<T> {
        this.ptr
    }

    pub fn into_non_null(this: Self) -> NonNull<T> {
        let ptr = Self::as_non_null(&this);
        Self::forget(this);
        ptr
    }

    pub unsafe fn from_non_null(ptr: NonNull<T>) -> Self {
        Self { ptr }
    }
}

impl<T> fmt::Debug for LocalBox<T>
where
    T: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T> Deref for LocalBox<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { self.ptr.as_ref() }
    }
}

impl<T> DerefMut for LocalBox<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { self.ptr.as_mut() }
    }
}

impl<T> Drop for LocalBox<T> {
    fn drop(&mut self) {
        let layout = Layout::new::<T>();
        unsafe {
            self.ptr.drop_in_place();
            dealloc(self.ptr.cast().as_ptr(), layout);
        }
    }
}
