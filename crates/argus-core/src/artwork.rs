//! Snapshot-owned icon alternatives. IDs are process-local and never written
//! into a history file. A source pins the same bytes as the metadata store.
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub id: u32,
    pub(crate) _png: Arc<[u8]>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Family {
    pub normal: Image,
    pub(crate) normal_pixels: u32,
    pub small: Option<Image>,
    pub large: Option<Image>,
    pub light: Option<Image>,
    pub dark: Option<Image>,
}

impl Family {
    pub fn select(&self, dark: bool, pixels: f32) -> u32 {
        let themed = if dark { &self.dark } else { &self.light };
        let sized = if pixels <= 20.0 && self.small.is_some() {
            self.small.as_ref()
        } else if pixels > self.normal_pixels as f32 {
            self.large.as_ref()
        } else {
            None
        };
        themed.as_ref().or(sized).unwrap_or(&self.normal).id
    }

    fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        [
            Some(&self.normal),
            self.small.as_ref(),
            self.large.as_ref(),
            self.light.as_ref(),
            self.dark.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|i| i.id)
    }
}

#[derive(Debug, Default)]
pub struct Artwork {
    pub app: Option<Arc<Family>>,
    pub windows: Vec<(isize, Arc<Family>)>,
    pub service_host: bool,
}

impl Artwork {
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.app
            .iter()
            .chain(self.windows.iter().map(|(_, f)| f))
            .flat_map(|f| f.ids())
    }

    pub fn window(&self, handle: isize) -> Option<&Family> {
        self.windows
            .iter()
            .find(|(h, _)| *h == handle)
            .map(|(_, f)| &**f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_overrides_size_and_missing_sizes_use_the_master() {
        let image = |id| Image {
            id,
            _png: Arc::from([]),
        };
        let f = Family {
            normal: image(1),
            normal_pixels: 32,
            small: Some(image(2)),
            large: Some(image(3)),
            light: Some(image(4)),
            dark: None,
        };
        assert_eq!(f.select(true, 20.), 2);
        assert_eq!(f.select(true, 24.), 1);
        assert_eq!(f.select(true, 64.), 3);
        assert_eq!(f.select(false, 20.), 4);
        assert_eq!(f.select(false, 48.), 4);
    }
}
