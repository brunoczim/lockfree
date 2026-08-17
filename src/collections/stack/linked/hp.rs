use std::{
    mem::MaybeUninit,
    ptr::{NonNull, null_mut},
};

use crate::{
    cell::UnsafeCell,
    hp::{HpConfig, HpLocal},
    sync::{
        Arc,
        atomic::{AtomicPtr, Ordering},
    },
    util::{
        LocalBox,
        atomic_ptr_with_mut,
        unsafe_cell_with_get,
        unsafe_cell_with_mut,
    },
};

#[derive(Debug)]
pub struct StackConfig {
    pub scan_threshold: usize,
}

#[derive(Debug)]
struct Node<T> {
    elem: UnsafeCell<MaybeUninit<T>>,
    next: Option<NonNull<Self>>,
}

#[derive(Debug)]
struct StackShared<T> {
    top: AtomicPtr<Node<T>>,
}

impl<T> StackShared<T> {
    pub fn new() -> Self {
        Self { top: AtomicPtr::new(null_mut()) }
    }
}

impl<T> Drop for StackShared<T> {
    fn drop(&mut self) {
        let mut curr_ptr =
            NonNull::new(atomic_ptr_with_mut(&mut self.top, |ptr| *ptr));

        while let Some(curr_non_null) = curr_ptr {
            let mut curr = unsafe { LocalBox::from_non_null(curr_non_null) };
            unsafe {
                unsafe_cell_with_mut(&mut curr.elem, |ptr| {
                    ptr.assume_init_drop()
                })
            }
            curr_ptr = curr.next;
        }
    }
}

unsafe impl<T> Send for StackShared<T> where T: Send {}
unsafe impl<T> Sync for StackShared<T> where T: Send {}

#[derive(Debug)]
pub struct Stack<T> {
    shared: Arc<StackShared<T>>,
    hp: HpLocal<Node<T>>,
}

impl<T> Stack<T> {
    pub fn new() -> Self {
        Self::with_config(StackConfig { scan_threshold: 8 })
    }

    pub fn with_config(config: StackConfig) -> Self {
        let shared = Arc::new(StackShared::new());
        let hp = HpLocal::with_config(HpConfig {
            entries_per_thread: 1,
            scan_threshold: config.scan_threshold,
        });
        Self { shared, hp }
    }

    pub fn push(&mut self, elem: T) {
        let mut node = LocalBox::new(Node {
            elem: UnsafeCell::new(MaybeUninit::new(elem)),
            next: None,
        });

        let mut top = self.shared.top.load(Ordering::Relaxed);

        loop {
            node.next = NonNull::new(top);
            match self.shared.top.compare_exchange(
                top,
                LocalBox::as_non_null(&node).as_ptr(),
                Ordering::SeqCst,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => top = actual,
            }
        }

        LocalBox::forget(node);
    }

    pub fn pop(&mut self) -> Option<T> {
        let mut top = self.shared.top.load(Ordering::Relaxed);

        loop {
            unsafe {
                self.hp.set_hazard(0, top);
            }
            let actual_top = self.shared.top.load(Ordering::SeqCst);
            if top != actual_top {
                top = actual_top;
                continue;
            }

            let top_non_null = NonNull::new(top)?;
            let next = unsafe {
                top_non_null
                    .as_ref()
                    .next
                    .map_or_else(null_mut, NonNull::as_ptr)
            };
            match self.shared.top.compare_exchange(
                top,
                next,
                Ordering::SeqCst,
                Ordering::Relaxed,
            ) {
                Ok(_) => unsafe {
                    let data = unsafe_cell_with_get(
                        &top_non_null.as_ref().elem,
                        |ptr| (*ptr).assume_init_read(),
                    );
                    self.hp.set_hazard(0, null_mut());
                    self.hp.retire(top_non_null);
                    break Some(data);
                },
                Err(actual) => top = actual,
            }
        }
    }
}

impl<T> Clone for Stack<T> {
    fn clone(&self) -> Self {
        Self { hp: self.hp.clone(), shared: self.shared.clone() }
    }
}

unsafe impl<T> Send for Stack<T> where T: Send {}
unsafe impl<T> Sync for Stack<T> where T: Send {}

#[cfg(test)]
mod test {
    use crate::collections::stack::linked::hp::Stack;

    #[test]
    fn empty_pops_none() {
        let mut stack = Stack::<i32>::new();
        assert_eq!(stack.pop(), None);
    }

    #[test]
    fn empty_pops_none_multi() {
        let stack_0 = Stack::<i32>::new();
        let mut stack_1 = stack_0.clone();
        assert_eq!(stack_1.pop(), None);
    }

    #[test]
    fn push_pop_is_some() {
        let mut stack = Stack::<i32>::new();
        stack.push(31);
        assert_eq!(stack.pop(), Some(31));
    }

    #[test]
    fn push_pop_is_some_multi() {
        let mut stack_0 = Stack::<i32>::new();
        let mut stack_1 = stack_0.clone();
        stack_0.push(31);
        assert_eq!(stack_1.pop(), Some(31));
    }

    #[test]
    fn push_pop_pop_is_none() {
        let mut stack = Stack::<i32>::new();
        stack.push(31);
        assert_eq!(stack.pop(), Some(31));
        assert_eq!(stack.pop(), None);
    }

    #[test]
    fn push_pop_pop_is_none_multi() {
        let mut stack_0 = Stack::<i32>::new();
        let mut stack_1 = stack_0.clone();
        stack_0.push(31);
        assert_eq!(stack_1.pop(), Some(31));
        assert_eq!(stack_0.pop(), None);
        assert_eq!(stack_1.pop(), None);
    }

    #[test]
    fn multiple_push_pops_order() {
        let mut stack = Stack::<i32>::new();
        stack.push(31);
        stack.push(295);
        assert_eq!(stack.pop(), Some(295));
        assert_eq!(stack.pop(), Some(31));
        assert_eq!(stack.pop(), None);
        stack.push(123);
        stack.push(234);
        assert_eq!(stack.pop(), Some(234));
        stack.push(96);
        assert_eq!(stack.pop(), Some(96));
        assert_eq!(stack.pop(), Some(123));
        assert_eq!(stack.pop(), None);
    }

    #[test]
    fn multiple_push_pops_order_multi() {
        let mut stack_0 = Stack::<i32>::new();
        let mut stack_1 = stack_0.clone();
        stack_0.push(31);
        stack_1.push(295);
        assert_eq!(stack_0.pop(), Some(295));
        assert_eq!(stack_1.pop(), Some(31));
        assert_eq!(stack_1.pop(), None);
        assert_eq!(stack_0.pop(), None);
        stack_1.push(123);
        stack_0.push(234);
        assert_eq!(stack_0.pop(), Some(234));
        stack_1.push(96);
        assert_eq!(stack_0.pop(), Some(96));
        assert_eq!(stack_1.pop(), Some(123));
        assert_eq!(stack_1.pop(), None);
        assert_eq!(stack_0.pop(), None);
    }
}

#[cfg(all(test, feature = "loom"))]
mod loom_test {
    #[cfg(all(feature = "loom-small-models"))]
    mod small {

        use loom::thread;

        use crate::collections::stack::linked::hp::Stack;

        #[test]
        fn stack_two_threads_only_pop_before_push() {
            const VALUES: [i32; 4] = [0x2, 0x1 + 0x4, 0x80 + 0x8, 0x100 + 0x10];

            loom::model(|| {
                let mut stack = Stack::new();

                let thread = {
                    let mut stack = stack.clone();
                    thread::spawn(move || {
                        let mut output = 0;
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        stack.push(VALUES[0]);
                        stack.push(VALUES[1]);
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        output
                    })
                };

                let mut output = 0;
                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }
                stack.push(VALUES[2]);
                stack.push(VALUES[3]);
                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                output += thread.join().unwrap();

                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                assert_eq!(output, VALUES.into_iter().sum());
            });
        }

        #[test]
        fn stack_two_threads_only_pop_after() {
            const VALUES: [i32; 4] = [0x2, 0x1 + 0x4, 0x80 + 0x8, 0x100 + 0x10];

            loom::model(|| {
                let mut stack = Stack::new();

                let thread = {
                    let mut stack = stack.clone();
                    thread::spawn(move || {
                        let mut output = 0;
                        stack.push(VALUES[0]);
                        stack.push(VALUES[1]);
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        output
                    })
                };

                let mut output = 0;
                stack.push(VALUES[2]);
                stack.push(VALUES[3]);
                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                output += thread.join().unwrap();

                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                assert_eq!(output, VALUES.into_iter().sum());
            });
        }
    }

    #[cfg(all(feature = "loom-large-models"))]
    mod large {

        use loom::thread;

        use crate::collections::stack::linked::hp::Stack;

        #[test]
        fn stack_three_threads_pop_before_push() {
            const VALUES: [i32; 6] = [
                0x2,
                0x1 + 0x4,
                0x80 + 0x8,
                0x100 + 0x10,
                0x1000 + 0x800 + 0x400,
                0x2000 + 0x200,
            ];

            loom::model(|| {
                let mut stack = Stack::new();

                let thread_0 = {
                    let mut stack = stack.clone();
                    thread::spawn(move || {
                        let mut output = 0;
                        stack.push(VALUES[0]);
                        stack.push(VALUES[1]);
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        output
                    })
                };
                let thread_1 = {
                    let mut stack = stack.clone();
                    thread::spawn(move || {
                        let mut output = 0;
                        stack.push(VALUES[2]);
                        stack.push(VALUES[3]);
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        output
                    })
                };

                let mut output = 0;
                stack.push(VALUES[4]);
                stack.push(VALUES[5]);
                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                output += thread_0.join().unwrap();
                output += thread_1.join().unwrap();

                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                assert_eq!(output, VALUES.into_iter().sum());
            });
        }

        #[test]
        fn stack_three_threads_consistent_only_pop_after() {
            const VALUES: [i32; 6] = [
                0x2,
                0x1 + 0x4,
                0x80 + 0x8,
                0x100 + 0x10,
                0x1000 + 0x800 + 0x400,
                0x2000 + 0x200,
            ];

            loom::model(|| {
                let mut stack = Stack::new();

                let thread_0 = {
                    let mut stack = stack.clone();
                    thread::spawn(move || {
                        let mut output = 0;
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        stack.push(VALUES[0]);
                        stack.push(VALUES[1]);
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        output
                    })
                };
                let thread_1 = {
                    let mut stack = stack.clone();
                    thread::spawn(move || {
                        let mut output = 0;
                        stack.push(VALUES[2]);
                        stack.push(VALUES[3]);
                        for _ in VALUES {
                            if let Some(value) = stack.pop() {
                                assert!(VALUES.contains(&value), "got {value}");
                                output += value;
                            }
                        }
                        output
                    })
                };

                let mut output = 0;
                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }
                stack.push(VALUES[4]);
                stack.push(VALUES[5]);
                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                output += thread_0.join().unwrap();
                output += thread_1.join().unwrap();

                for _ in VALUES {
                    if let Some(value) = stack.pop() {
                        assert!(VALUES.contains(&value), "got {value}");
                        output += value;
                    }
                }

                assert_eq!(output, VALUES.into_iter().sum());
            });
        }
    }
}
