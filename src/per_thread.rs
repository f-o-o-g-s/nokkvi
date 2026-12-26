//! A process-wide static that a test build keeps per thread.
//!
//! The theme's flags are process-wide: every widget reads them while it draws.
//! libtest runs each test on a thread of its own, many at once, so in a test
//! build each thread has its own copy: a test sets the look it needs and
//! neither waits for another test nor changes what that one sees. The app's
//! own build has the plain static.

/// Reads as the `T` this thread owns: made the first time the thread asks,
/// and leaked, so a `&'static T` stays one.
#[cfg(test)]
pub(crate) struct PerThread<T: 'static>(pub(crate) &'static std::thread::LocalKey<&'static T>);

#[cfg(test)]
impl<T: 'static> std::ops::Deref for PerThread<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.with(|value| *value)
    }
}

/// Wraps one `static`, doc comment and all. The initialiser runs once per
/// thread in a test build, so what costs something to build belongs in a
/// static of its own that this one starts from.
macro_rules! per_thread {
    ($(#[$meta:meta])* $vis:vis static $name:ident: $ty:ty = $init:expr;) => {
        $(#[$meta])*
        #[cfg(not(test))]
        $vis static $name: $ty = $init;

        $(#[$meta])*
        #[cfg(test)]
        $vis static $name: $crate::per_thread::PerThread<$ty> = {
            thread_local! {
                static HERE: &'static $ty = {
                    let value: $ty = $init;
                    Box::leak(Box::new(value))
                };
            }
            $crate::per_thread::PerThread(&HERE)
        };
    };
}
pub(crate) use per_thread;

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    per_thread! {
        static COUNT: AtomicU32 = AtomicU32::new(3);
    }

    #[test]
    fn each_thread_has_its_own() {
        COUNT.store(5, Ordering::Relaxed);
        let beside = std::thread::spawn(|| {
            let found = COUNT.load(Ordering::Relaxed);
            COUNT.store(7, Ordering::Relaxed);
            found
        });
        assert_eq!(beside.join().expect("the other thread"), 3);
        assert_eq!(COUNT.load(Ordering::Relaxed), 5);
    }
}
