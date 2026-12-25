//! From the photo as shown (cropped, straightened, turned) to the coordinates retouching spots and
//! masks are kept in, and back. A shown point is a fraction of the shown picture's width and height;
//! lengths are fractions of the photo's long edge, as LightCraft keeps them.

use crate::{DevelopSettings, Foto};
use lightcraft_geom::Point;
use lightcraft_pipeline::geometry::Frame;

/// How a photo is framed with some settings.
pub struct Inquadratura {
    spazio: Frame,
    /// The same, for masks, which live on the photo as shot.
    maschere: Frame,
}

impl Inquadratura {
    /// The framing of `foto` developed with `s`.
    #[must_use]
    pub fn nuova(foto: &Foto, s: &DevelopSettings) -> Self {
        let spazio = lightcraft_pipeline::frame_for(&foto.sorgente, &foto.info, s, true);
        let maschere = spazio.for_mask(true).into_owned();
        Self { spazio, maschere }
    }

    /// Width over height of the shown picture.
    #[must_use]
    pub fn aspetto(&self) -> f64 {
        self.spazio.aspect()
    }

    /// The photo's sides over its long one, before the crop.
    #[must_use]
    pub fn lati(&self) -> (f64, f64) {
        let l = self.spazio.ow.max(self.spazio.oh).max(1e-9);
        (self.spazio.ow / l, self.spazio.oh / l)
    }

    /// A length in long edges as a fraction of the shown picture's width.
    #[must_use]
    pub fn larghezza(&self, lungo: f64) -> f64 {
        lungo * self.spazio.px_per_long(1)
    }

    /// The other way: a fraction of the shown width, in long edges.
    #[must_use]
    pub fn in_lunghi(&self, larghezza: f64) -> f64 {
        larghezza / self.spazio.px_per_long(1).max(1e-12)
    }

    /// Where a shown point is for the retouching spots.
    #[must_use]
    pub fn a_macchie(&self, x: f64, y: f64) -> Point {
        self.spazio.out_to_norm(1, 1).apply(Point::new(x, y))
    }

    /// Where a retouching point is shown.
    #[must_use]
    pub fn da_macchie(&self, p: Point) -> (f64, f64) {
        let q = self.spazio.norm_to_out(1, 1).apply(p);
        (q.x, q.y)
    }

    /// Where a shown point is on the photo before its perspective is corrected.
    #[must_use]
    pub fn a_dritta(&self, x: f64, y: f64) -> Point {
        self.spazio.transformed_to_corrected(self.a_macchie(x, y))
    }

    /// Where a point of the photo before its perspective is corrected is shown.
    #[must_use]
    pub fn da_dritta(&self, p: Point) -> (f64, f64) {
        self.da_macchie(self.spazio.corrected_to_transformed(p))
    }

    /// Where a shown point is for the masks.
    #[must_use]
    pub fn a_maschere(&self, x: f64, y: f64) -> Point {
        self.maschere.norm_to_mask(self.a_macchie(x, y))
    }

    /// Where a mask's point is shown.
    #[must_use]
    pub fn da_maschere(&self, p: Point) -> (f64, f64) {
        self.da_macchie(self.maschere.mask_to_norm(p))
    }

    /// Where a shown point is on the photo as the camera turned it, before the user's turns.
    #[must_use]
    pub fn a_sorgente(&self, x: f64, y: f64) -> Point {
        let p = self.a_maschere(x, y);
        let (x, y) = self.spazio.orient.inverse().map(p.x, p.y, 1.0, 1.0);
        Point::new(x, y)
    }

    /// Where a point of the photo as the camera turned it is shown.
    #[must_use]
    pub fn da_sorgente(&self, p: Point) -> (f64, f64) {
        let (x, y) = self.spazio.orient.map(p.x, p.y, 1.0, 1.0);
        self.da_maschere(Point::new(x, y))
    }

    /// A mask's point in long edges, the measure its ellipses are kept in, and back.
    #[must_use]
    pub fn a_lunghi(&self, p: Point) -> (f64, f64) {
        let q = self.maschere.norm_to_long(p);
        (q.x, q.y)
    }

    /// The other way: the mask point at (`x`, `y`) long edges.
    #[must_use]
    pub fn da_lunghi(&self, x: f64, y: f64) -> Point {
        let (a, b) = self.lati();
        Point::new(x / a, y / b)
    }

    /// Puts a mask kept in an older way on the photo as shot, so it can be moved.
    pub fn fissa(&self, m: &mut crate::maschere::Mask) {
        lightcraft_pipeline::mask_space::attach(m, &self.spazio);
    }
}
