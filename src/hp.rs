use std::{
    fmt,
    mem,
    ptr::{NonNull, null_mut},
};

use crate::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering},
    },
    util::{LocalBox, atomic_ptr_with_mut},
};

#[derive(Debug)]
pub struct InvalidHazardIndex;

impl fmt::Display for InvalidHazardIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid hazard pointer index")
    }
}

#[derive(Debug, Clone)]
pub struct HpConfig {
    pub entries_per_thread: usize,
    pub scan_threshold: usize,
}

#[derive(Debug)]
struct Orphaned<T> {
    pointer: AtomicPtr<NonNull<T>>,
    length: AtomicUsize,
    capacity: AtomicUsize,
}

impl<T> Orphaned<T> {
    pub fn new() -> Self {
        Self {
            pointer: AtomicPtr::new(null_mut()),
            length: AtomicUsize::new(0),
            capacity: AtomicUsize::new(0),
        }
    }

    pub unsafe fn register(&self, mut retired: Vec<NonNull<T>>) {
        let pointer = retired.as_mut_ptr();
        let length = retired.len();
        let capacity = retired.capacity();
        mem::forget(retired);
        self.length.store(length, Ordering::Relaxed);
        self.capacity.store(capacity, Ordering::Relaxed);
        self.pointer.store(pointer, Ordering::SeqCst);
    }

    pub fn take(&self) -> Option<Vec<NonNull<T>>> {
        let pointer = self.pointer.swap(null_mut(), Ordering::SeqCst);
        if pointer.is_null() {
            return None;
        }
        let len = self.length.load(Ordering::Relaxed);
        let capacity = self.capacity.load(Ordering::Relaxed);
        unsafe { Some(Vec::from_raw_parts(pointer, len, capacity)) }
    }
}

#[derive(Debug)]
struct ThreadRecord<T> {
    entries: Box<[AtomicPtr<T>]>,
    next: AtomicPtr<Self>,
    active: AtomicBool,
    orphaned: Orphaned<T>,
}

#[derive(Debug)]
struct HpShared<T> {
    config: HpConfig,
    records: AtomicPtr<ThreadRecord<T>>,
}

impl<T> HpShared<T> {
    pub fn with_config(config: HpConfig) -> Self {
        Self { records: AtomicPtr::new(null_mut()), config }
    }

    fn alloc_record(&self) -> NonNull<ThreadRecord<T>> {
        let mut curr = self.records.load(Ordering::Acquire);
        unsafe {
            while let Some(curr_non_null) = NonNull::new(curr) {
                let curr_ref = curr_non_null.as_ref();
                match curr_ref.active.compare_exchange(
                    false,
                    true,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return curr_non_null,
                    Err(_) => curr = curr_ref.next.load(Ordering::Acquire),
                }
            }
        }

        let mut entries = Vec::with_capacity(self.config.entries_per_thread);
        for _ in 0 .. self.config.entries_per_thread {
            entries.push(AtomicPtr::new(null_mut()));
        }

        let mut record = LocalBox::new(ThreadRecord {
            next: AtomicPtr::new(null_mut()),
            active: AtomicBool::new(true),
            entries: entries.into_boxed_slice(),
            orphaned: Orphaned::new(),
        });

        let mut next = self.records.load(Ordering::Acquire);
        loop {
            atomic_ptr_with_mut(&mut record.next, |ptr| *ptr = next);
            match self.records.compare_exchange(
                next,
                LocalBox::as_non_null(&record).as_ptr(),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => {
                    next = actual;
                },
            }
        }
        LocalBox::into_non_null(record)
    }

    fn collect_hazards(&self, dest: &mut Vec<NonNull<T>>) {
        unsafe {
            let mut curr = self.records.load(Ordering::Acquire);
            while let Some(curr_ref) = curr.as_ref() {
                for entry in &curr_ref.entries {
                    let ptr = entry.load(Ordering::SeqCst);
                    if let Some(non_null) = NonNull::new(ptr) {
                        dest.push(non_null);
                    }
                }
                curr = curr_ref.next.load(Ordering::Acquire);
            }
        }
    }

    fn adopt_orphaned(&self, output: &mut Vec<NonNull<T>>) {
        unsafe {
            let mut curr = self.records.load(Ordering::Acquire);
            while let Some(curr_ref) = curr.as_ref() {
                if let Some(mut orphaned) = curr_ref.orphaned.take() {
                    output.append(&mut orphaned);
                }
                curr = curr_ref.next.load(Ordering::Acquire);
            }
        }
    }
}

impl<T> Drop for HpShared<T> {
    fn drop(&mut self) {
        let mut curr_ptr = self.records.load(Ordering::Acquire);
        while let Some(curr_non_null) = NonNull::new(curr_ptr) {
            let curr = unsafe { LocalBox::from_non_null(curr_non_null) };
            if let Some(orphaned) = curr.orphaned.take() {
                for non_null in orphaned {
                    unsafe {
                        LocalBox::from_non_null(non_null);
                    }
                }
            }
            curr_ptr = curr.next.load(Ordering::Acquire)
        }
    }
}

unsafe impl<T> Send for HpShared<T> where T: Send {}
unsafe impl<T> Sync for HpShared<T> where T: Send {}

#[derive(Debug)]
pub struct HpLocal<T> {
    shared: Arc<HpShared<T>>,
    record: NonNull<ThreadRecord<T>>,
    retiring: Vec<NonNull<T>>,
    recycled_retiring: Vec<NonNull<T>>,
    hazards: Vec<NonNull<T>>,
}

impl<T> HpLocal<T> {
    fn create(shared: Arc<HpShared<T>>) -> Self {
        let record = shared.alloc_record();
        let retiring =
            unsafe { record.as_ref().orphaned.take().unwrap_or_default() };

        Self {
            shared,
            record,
            retiring,
            recycled_retiring: Vec::new(),
            hazards: Vec::new(),
        }
    }

    pub fn with_config(config: HpConfig) -> Self {
        let shared = Arc::new(HpShared::with_config(config));
        Self::create(shared)
    }

    pub unsafe fn set_hazard(&mut self, index: usize, pointer: *mut T) {
        unsafe {
            self.try_set_hazard(index, pointer).expect("index out of bounds")
        }
    }

    pub unsafe fn try_set_hazard(
        &mut self,
        index: usize,
        pointer: *mut T,
    ) -> Result<(), InvalidHazardIndex> {
        unsafe {
            self.record
                .as_ref()
                .entries
                .get(index)
                .ok_or(InvalidHazardIndex)?
                .store(pointer, Ordering::SeqCst);
        }
        Ok(())
    }

    pub unsafe fn retire(&mut self, ptr: NonNull<T>) {
        self.retiring.push(ptr);

        if self.retiring.len() >= self.shared.config.scan_threshold {
            unsafe {
                self.scan();
            }
        }
    }

    unsafe fn scan(&mut self) {
        self.shared.adopt_orphaned(&mut self.retiring);
        self.shared.collect_hazards(&mut self.hazards);
        for non_null in self.retiring.drain(..) {
            if self.hazards.contains(&non_null) {
                self.recycled_retiring.push(non_null);
            } else {
                unsafe {
                    LocalBox::from_non_null(non_null);
                }
            }
        }
        mem::swap(&mut self.retiring, &mut self.recycled_retiring);
        self.hazards.clear();
    }
}

impl<T> Clone for HpLocal<T> {
    fn clone(&self) -> Self {
        Self::create(self.shared.clone())
    }
}

impl<T> Drop for HpLocal<T> {
    fn drop(&mut self) {
        unsafe {
            for entry in &self.record.as_ref().entries {
                entry.store(null_mut(), Ordering::SeqCst);
            }
        }
        let retiring = mem::take(&mut self.retiring);
        if !retiring.is_empty() {
            unsafe {
                self.record.as_ref().orphaned.register(retiring);
            }
        }
        unsafe {
            self.record.as_ref().active.store(false, Ordering::Relaxed);
        }
    }
}

unsafe impl<T> Send for HpLocal<T> where T: Send {}
unsafe impl<T> Sync for HpLocal<T> where T: Send {}
