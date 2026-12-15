//! Visual privacy only. Covers are owned by FaceSentinel, never by the selected application.
use super::PlatformError;

pub trait Shield: Send {
    /// Request coverage without blocking the policy worker.
    fn cover(&mut self) -> Result<(), PlatformError>;
    fn failed(&self) -> bool;
    fn uncover(&mut self);
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{WindowsShield, running_apps};

#[cfg(any(target_os = "macos", test))]
mod hide;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{MacShield, running_apps};

#[cfg(any(windows, test))]
mod layout {
    use super::PlatformError;
    use std::collections::BTreeMap;
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) struct Rect {
        pub left: i32,
        pub top: i32,
        pub width: i32,
        pub height: i32,
    }
    pub(super) struct Target {
        pub key: (usize, u32),
        pub image: String,
        pub bounds: Rect,
        pub supported: bool,
    }
    pub(super) trait Cover: Sized {
        fn place(previous: Option<&mut Self>, bounds: Rect) -> Result<Option<Self>, PlatformError>;
    }
    /// Drops only our own covers when a window disappears or is manually minimized.
    pub(super) fn sync<C: Cover>(
        covers: &mut BTreeMap<(usize, u32), C>,
        selected: &[String],
        targets: Vec<Target>,
    ) -> Result<(), PlatformError> {
        let mut next = BTreeMap::new();
        for t in targets {
            if !selected.contains(&t.image) {
                continue;
            }
            if !t.supported || t.bounds.width <= 0 || t.bounds.height <= 0 {
                return Err(PlatformError::Unsupported);
            }
            next.insert(t.key, t.bounds);
        }
        for (&key, &rect) in &next {
            if let Some(cover) = C::place(covers.get_mut(&key), rect)? {
                covers.insert(key, cover);
            }
        }
        covers.retain(|key, _| next.contains_key(key));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{layout::*, *};
    use std::collections::BTreeMap;
    struct Mock(Rect);
    impl Cover for Mock {
        fn place(old: Option<&mut Self>, r: Rect) -> Result<Option<Self>, PlatformError> {
            if let Some(m) = old {
                m.0 = r;
                Ok(None)
            } else {
                Ok(Some(Self(r)))
            }
        }
    }
    fn target(id: usize, x: i32, width: i32) -> Target {
        Target {
            key: (id, 3),
            image: "A/app.exe".into(),
            bounds: Rect {
                left: x,
                top: -200,
                width,
                height: 600,
            },
            supported: true,
        }
    }
    #[test]
    fn physical_layout_changes_and_recreation() {
        let mut covers = BTreeMap::<_, Mock>::new();
        let apps = ["A/app.exe".to_owned()];
        let mut other = target(3, 0, 800);
        other.image = "B/app.exe".into();
        sync(
            &mut covers,
            &apps,
            vec![target(1, -1920, 1200), target(2, 400, 1800), other],
        )
        .unwrap();
        assert_eq!(covers.len(), 2);
        assert_eq!(covers[&(1, 3)].0.left, -1920);
        sync(
            &mut covers,
            &apps,
            vec![target(1, -200, 1750), target(4, 50, 1000)],
        )
        .unwrap();
        assert_eq!(covers[&(1, 3)].0.width, 1750);
        assert!(!covers.contains_key(&(2, 3)));
        assert!(covers.contains_key(&(4, 3)));
        sync(&mut covers, &apps, vec![]).unwrap();
        assert!(covers.is_empty());
    }
    #[test]
    fn unsupported_windows_never_claim_success() {
        let mut covers = BTreeMap::<_, Mock>::new();
        let mut w = target(1, 0, 1920);
        w.supported = false;
        assert_eq!(
            sync(&mut covers, &["A/app.exe".into()], vec![w]),
            Err(PlatformError::Unsupported)
        );
    }
}
