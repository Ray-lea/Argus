//! The visuals of a chart tree outlive it. When a complete frame takes the
//! tree's place for a new sample, its visuals, clips and transforms stay (their
//! sheets released), and the next tree takes them over one by one, setting only
//! what differs. On the logical-processor grid, making some sixty visuals anew
//! for every sample and committing them took most of an installation.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Parent {
    Root,
    Group,
}

/// What a visual of the tree shows, and how.
#[derive(Clone, Copy)]
pub(super) struct Look<'a> {
    pub(super) content: &'a IDCompositionSurface,
    /// Moving sheets and scaled phase blocks interpolate between texels.
    pub(super) linear: bool,
    /// `None` leaves the offset to the layer (`Layer::place`).
    pub(super) offset: Option<(f32, f32)>,
    /// `None` leaves the leaf opacity to the layer (`Layer::place`).
    pub(super) opacity: Option<f32>,
    pub(super) transform: Option<&'a IDCompositionTransform>,
}

/// A clipped visual of the tree and what it was last given.
struct Piece {
    parent: Parent,
    /// The parent's child, holding the clip; `visual` is its only child.
    holder: IDCompositionVisual,
    rectangle: IDCompositionRectangleClip,
    visual: IDCompositionVisual,
    clip: RECT,
    content: Option<IDCompositionSurface>,
    linear: bool,
    /// `None` once something else may have moved the visual.
    offset: Option<(f32, f32)>,
    /// `None` once a layer manages the leaf visual's opacity.
    opacity: Option<f32>,
    transform: Option<IDCompositionTransform>,
}

/// The transforms of an image layer: its own matrices and the groups that add
/// the shared offset to them (`SharedShift`).
#[derive(Clone)]
pub(super) struct LayerMotion {
    pub(super) transform: IDCompositionMatrixTransform,
    pub(super) moving: IDCompositionTransform,
    /// The stride, own matrix and group of the sparse phase visuals.
    pub(super) phases: Option<(f32, IDCompositionMatrixTransform, IDCompositionTransform)>,
}

/// The visuals of an installed tree, or of one a complete frame replaced.
pub(super) struct Skeleton {
    root: IDCompositionVisual,
    group: IDCompositionVisual,
    /// The clip of the group's backdrop; `None` when the root holds the layers.
    area: Option<RECT>,
    root_content: Option<IDCompositionSurface>,
    pieces: Vec<Piece>,
    motions: Vec<LayerMotion>,
    pub(super) shift: SharedShift,
}

impl Skeleton {
    pub(super) fn root(&self) -> &IDCompositionVisual {
        &self.root
    }

    pub(super) fn group(&self) -> &IDCompositionVisual {
        &self.group
    }

    /// Lets go of the sheets of a tree that is no longer shown, keeping
    /// `backdrop`, which the output still holds.
    pub(super) fn release_sheets(&mut self, backdrop: &IDCompositionSurface) -> Result<()> {
        for piece in &mut self.pieces {
            if piece.content.as_ref().is_some_and(|c| c != backdrop) {
                unsafe { piece.visual.SetContent(None::<&windows::core::IUnknown>)? };
                piece.content = None;
            }
        }
        if self.root_content.as_ref().is_some_and(|c| c != backdrop) {
            unsafe { self.root.SetContent(None::<&windows::core::IUnknown>)? };
            self.root_content = None;
        }
        Ok(())
    }
}

/// Makes the visuals of a new tree in the order it draws them, taking over a
/// spare tree's visual of the same parent in the same place where there is one.
pub(super) struct Visuals<'a> {
    dev: &'a IDCompositionDevice,
    root: IDCompositionVisual,
    group: IDCompositionVisual,
    area: Option<RECT>,
    group_attached: bool,
    root_content: Option<IDCompositionSurface>,
    pieces: Vec<Piece>,
    spare: [VecDeque<Piece>; 2],
    spare_motions: VecDeque<LayerMotion>,
    motions: Vec<LayerMotion>,
    shift: SharedShift,
    /// How many visuals came from the spare tree.
    pub(super) reused: usize,
}

impl<'a> Visuals<'a> {
    /// A tree whose group has the backdrop clip `area`, on the visuals of
    /// `spare` when its group has the same.
    pub(super) fn new(
        dev: &'a IDCompositionDevice,
        spare: Option<Skeleton>,
        area: Option<RECT>,
    ) -> Result<Self> {
        if let Some(spare) = spare.filter(|spare| spare.area == area) {
            let mut queues = [VecDeque::new(), VecDeque::new()];
            for piece in spare.pieces {
                queues[piece.parent as usize].push_back(piece);
            }
            return Ok(Self {
                dev,
                root: spare.root,
                group: spare.group,
                area,
                group_attached: true,
                root_content: spare.root_content,
                pieces: Vec::new(),
                spare: queues,
                spare_motions: spare.motions.into(),
                motions: Vec::new(),
                shift: spare.shift,
                reused: 0,
            });
        }
        let root = unsafe { dev.CreateVisual()? };
        let group = if area.is_some() {
            unsafe {
                let group = dev.CreateVisual()?;
                let output = dev
                    .cast::<IDCompositionDevice3>()?
                    .CreateColorMatrixEffect()?;
                output.SetClampOutput(true)?;
                group.SetEffect(&output)?;
                group
            }
        } else {
            root.clone()
        };
        Ok(Self {
            dev,
            root,
            group,
            area,
            group_attached: area.is_none(),
            root_content: None,
            pieces: Vec::new(),
            spare: [VecDeque::new(), VecDeque::new()],
            spare_motions: VecDeque::new(),
            motions: Vec::new(),
            shift: SharedShift::new(dev)?,
            reused: 0,
        })
    }

    pub(super) fn shift(&mut self) -> &mut SharedShift {
        &mut self.shift
    }

    /// Puts the group above the root's children made so far.
    pub(super) fn attach_group(&mut self) -> Result<()> {
        if !self.group_attached {
            unsafe { self.root.AddVisual(&self.group, false, None)? };
            self.group_attached = true;
        }
        Ok(())
    }

    /// The root's own content, when it holds the layers without a group.
    pub(super) fn root_content(&mut self, content: &IDCompositionSurface) -> Result<()> {
        if self.root_content.as_ref() != Some(content) {
            unsafe { self.root.SetContent(content)? };
            self.root_content = Some(content.clone());
        }
        Ok(())
    }

    /// The next visual of `parent`, clipped to `clip`.
    pub(super) fn child(
        &mut self,
        parent: Parent,
        clip: RECT,
        look: Look,
    ) -> Result<IDCompositionVisual> {
        let mut piece = match self.spare[parent as usize].pop_front() {
            Some(piece) => {
                self.reused += 1;
                piece
            }
            None => unsafe {
                let holder = self.dev.CreateVisual()?;
                let rectangle = self.dev.CreateRectangleClip()?;
                rectangle.SetLeft2(clip.left as f32)?;
                rectangle.SetTop2(clip.top as f32)?;
                rectangle.SetRight2(clip.right as f32)?;
                rectangle.SetBottom2(clip.bottom as f32)?;
                holder.SetClip(&rectangle)?;
                let visual = self.dev.CreateVisual()?;
                holder.AddVisual(&visual, false, None)?;
                let into = match parent {
                    Parent::Root => &self.root,
                    Parent::Group => &self.group,
                };
                into.AddVisual(&holder, false, None)?;
                Piece {
                    parent,
                    holder,
                    rectangle,
                    visual,
                    clip,
                    content: None,
                    linear: false,
                    offset: Some((0., 0.)),
                    opacity: Some(1.),
                    transform: None,
                }
            },
        };
        unsafe {
            let (old, rectangle) = (piece.clip, &piece.rectangle);
            if old.left != clip.left {
                rectangle.SetLeft2(clip.left as f32)?;
            }
            if old.top != clip.top {
                rectangle.SetTop2(clip.top as f32)?;
            }
            if old.right != clip.right {
                rectangle.SetRight2(clip.right as f32)?;
            }
            if old.bottom != clip.bottom {
                rectangle.SetBottom2(clip.bottom as f32)?;
            }
            piece.clip = clip;
            let visual = &piece.visual;
            if piece.content.as_ref() != Some(look.content) {
                visual.SetContent(look.content)?;
                piece.content = Some(look.content.clone());
            }
            if piece.linear != look.linear {
                visual.SetBitmapInterpolationMode(if look.linear {
                    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR
                } else {
                    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_INHERIT
                })?;
                piece.linear = look.linear;
            }
            piece.offset = match look.offset {
                Some((x, y)) => {
                    let old = piece.offset;
                    if old.map(|o| o.0) != Some(x) {
                        visual.SetOffsetX2(x)?;
                    }
                    if old.map(|o| o.1) != Some(y) {
                        visual.SetOffsetY2(y)?;
                    }
                    Some((x, y))
                }
                None => None,
            };
            piece.opacity = match look.opacity {
                Some(opacity) => {
                    if piece.opacity != Some(opacity) {
                        visual
                            .cast::<IDCompositionVisual3>()?
                            .SetOpacity2(opacity)?;
                    }
                    Some(opacity)
                }
                None => None,
            };
            if piece.transform.as_ref() != look.transform {
                visual.SetTransform(look.transform)?;
                piece.transform = look.transform.cloned();
            }
        }
        let visual = piece.visual.clone();
        self.pieces.push(piece);
        Ok(visual)
    }

    /// The transforms of the next image layer, its sparse phase visuals moving
    /// with `stride` when it has them.
    pub(super) fn motion(&mut self, stride: Option<f32>) -> Result<LayerMotion> {
        let spare = self.spare_motions.pop_front();
        let motion = match spare
            .filter(|motion| motion.phases.as_ref().map(|(stride, ..)| *stride) == stride)
        {
            Some(motion) => motion,
            None => {
                let transform = unsafe { self.dev.CreateMatrixTransform()? };
                let moving = self.shift.moving(self.dev, &transform, None)?;
                let phases = match stride {
                    Some(stride) => {
                        let own = unsafe { self.dev.CreateMatrixTransform()? };
                        let moving = self.shift.moving(self.dev, &own, Some(stride))?;
                        Some((stride, own, moving))
                    }
                    None => None,
                };
                LayerMotion {
                    transform,
                    moving,
                    phases,
                }
            }
        };
        self.motions.push(motion.clone());
        Ok(motion)
    }

    /// The tree's visuals, once those of the spare tree it did not take over
    /// have left it.
    pub(super) fn finish(mut self) -> Result<Skeleton> {
        for piece in self.spare.iter_mut().flat_map(|queue| queue.drain(..)) {
            let from = match piece.parent {
                Parent::Root => &self.root,
                Parent::Group => &self.group,
            };
            unsafe { from.RemoveVisual(&piece.holder)? };
        }
        Ok(Skeleton {
            root: self.root,
            group: self.group,
            area: self.area,
            root_content: self.root_content,
            pieces: self.pieces,
            motions: self.motions,
            shift: self.shift,
        })
    }
}
