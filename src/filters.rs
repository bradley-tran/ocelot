//! What the property `filter` does to the colors of an element, such as a logo that is white on a dark bar.

use std::f32::consts::PI;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use blitz_dom::CopyStyleGetters;
use style::properties::ComputedValues;
use style::values::computed::effects::Filter as Kind;
use style::values::computed::transform::TransformOperation;
use style::values::generics::transform::Scale;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use crate::grid::Rgb;

/// How much red, green and blue count for how light a color is.
const LIGHT: [f32; 3] = [0.213, 0.715, 0.072];

/// A change of a color: what each part of the new one gets from the old one, and what is added to all of them.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Step {
    parts: [[f32; 3]; 3],
    more: f32,
}

impl Step {
    /// The same for all parts.
    fn even(factor: f32, more: f32) -> Self {
        let mut parts = [[0.0; 3]; 3];
        for (index, part) in parts.iter_mut().enumerate() {
            part[index] = factor;
        }
        Self { parts, more }
    }

    /// Goes from the color as it is to `whole`, which is reached at 1.
    fn towards(whole: [[f32; 3]; 3], amount: f32) -> Self {
        let mut step = Self::even(1.0 - amount, 0.0);
        for (row, whole) in step.parts.iter_mut().zip(whole) {
            for (part, whole) in row.iter_mut().zip(whole) {
                *part += whole * amount;
            }
        }
        step
    }

    /// Makes other colors of all, such as blue of yellow. They stay as light as they are.
    fn hue(angle: f32) -> Self {
        const ACROSS: [[f32; 3]; 3] = [
            [-0.213, -0.715, 0.928],
            [0.143, 0.140, -0.283],
            [-0.787, 0.715, 0.072],
        ];
        let (sin, cos) = angle.sin_cos();
        let mut step = Self::towards([LIGHT; 3], 1.0 - cos);
        for (row, across) in step.parts.iter_mut().zip(ACROSS) {
            for (part, across) in row.iter_mut().zip(across) {
                *part += across * sin;
            }
        }
        step
    }

    fn of(kind: &Kind) -> Option<Self> {
        // The numbers are those of the specification.
        const GRAY: [f32; 3] = [0.2126, 0.7152, 0.0722];
        const SEPIA: [[f32; 3]; 3] = [
            [0.393, 0.769, 0.189],
            [0.349, 0.686, 0.168],
            [0.272, 0.534, 0.131],
        ];
        let step = match kind {
            Kind::Brightness(factor) => Self::even(factor.0, 0.0),
            Kind::Contrast(factor) => Self::even(factor.0, 0.5 - 0.5 * factor.0),
            Kind::Invert(amount) => Self::even(1.0 - 2.0 * amount.0, amount.0),
            Kind::Grayscale(amount) => Self::towards([GRAY; 3], amount.0),
            Kind::Sepia(amount) => Self::towards(SEPIA, amount.0),
            Kind::Saturate(factor) => Self::towards([LIGHT; 3], 1.0 - factor.0),
            Kind::HueRotate(angle) => Self::hue(angle.radians()),
            // How much one can see of something is not about its colors. The others need more than a color.
            Kind::Opacity(_) | Kind::Blur(_) | Kind::DropShadow(_) | Kind::Url(_) => return None,
        };
        (step != Self::even(1.0, 0.0)).then_some(step)
    }

    fn apply(&self, color: [f32; 3]) -> [f32; 3] {
        self.parts.map(|parts| {
            let sum: f32 = parts.iter().zip(color).map(|(a, b)| a * b).sum();
            (sum + self.more).clamp(0.0, 1.0)
        })
    }
}

/// All that happens to the colors of something, also by the elements around it. Most have nothing of that.
#[derive(Clone, Default)]
pub struct Filter {
    steps: Option<Arc<[Step]>>,
}

impl Hash for Filter {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for Step { parts, more } in self.steps.iter().flat_map(|steps| steps.iter()) {
            (parts.map(|part| part.map(f32::to_bits)), more.to_bits()).hash(state);
        }
    }
}

impl Filter {
    /// What an element does to its colors, before those around it do what this one says.
    pub fn within(&self, style: &ComputedValues) -> Self {
        let own = style.get_effects().filter.0.iter();
        let mut steps: Vec<_> = own.filter_map(Step::of).collect();
        if steps.is_empty() {
            return self.clone();
        }
        steps.extend(self.steps.iter().flat_map(|steps| steps.iter()));
        Self {
            steps: Some(steps.into()),
        }
    }

    /// Makes dark colors light after everything else. They stay the same kind of color, such as blue.
    pub fn turned(&self) -> Self {
        // Black becomes as light as the texts on pages that are made dark.
        const MOST: f32 = 0.93;
        let steps = self.steps.iter().flat_map(|steps| steps.iter().copied());
        let turn = [Step::even(1.0 - 2.0 * MOST, MOST), Step::hue(PI)];
        Self {
            steps: Some(steps.chain(turn).collect()),
        }
    }

    pub fn color(&self, [r, g, b, alpha]: [f32; 4]) -> [f32; 4] {
        let steps = self.steps.iter().flat_map(|steps| steps.iter());
        let [r, g, b] = steps.fold([r, g, b], |color, step| step.apply(color));
        [r, g, b, alpha]
    }

    pub fn rgb(&self, color: Rgb) -> Rgb {
        let [r, g, b] = color.map(|part| f32::from(part) / 255.0);
        let [r, g, b, _] = self.color([r, g, b, 1.0]);
        [r, g, b].map(|part| (part * 255.0).round() as u8)
    }

    /// The same for the blocks of a picture, whose red, green and blue are multiplied by alpha.
    pub fn blocks<const N: usize>(&self, blocks: [[f32; 4]; N]) -> [[f32; 4]; N] {
        if self.steps.is_none() {
            return blocks;
        }
        blocks.map(|[r, g, b, alpha]| {
            if alpha == 0.0 {
                return [0.0; 4];
            }
            let whole = alpha * 255.0;
            let [r, g, b, _] = self.color([r / whole, g / whole, b / whole, alpha]);
            [r * whole, g * whole, b * whole, alpha]
        })
    }
}

/// How much one can see of an element, without what is around it.
pub fn opacity_of(style: &ComputedValues) -> f32 {
    if is_shrunk(style) {
        return 0.0;
    }
    let effects = style.get_effects();
    let filters = effects.filter.0.iter().map(|kind| match kind {
        Kind::Opacity(amount) => amount.0,
        _ => 1.0,
    });
    effects.opacity * filters.product::<f32>()
}

/// Whether a page makes an element so small that nothing is left of it, such as a menu that grows when it opens.
fn is_shrunk(style: &ComputedValues) -> bool {
    use TransformOperation as Change;
    let (own, layout) = (style.get_box(), style.clone_display());
    if own.transform.0.is_empty() && own.scale == Scale::None {
        return false;
    }
    // Words in a line cannot be changed like that, and neither can what has no box.
    let is_flow = layout.inside() == DisplayInside::Flow;
    if layout.is_contents() || (layout.outside() == DisplayOutside::Inline && is_flow) {
        return false;
    }
    let is_nothing = |across: f32, down: f32| across == 0.0 || down == 0.0;
    let mut changes = own.transform.0.iter();
    changes.any(|change| match change {
        Change::Scale(across, down) | Change::Scale3D(across, down, _) => {
            is_nothing(*across, *down)
        }
        Change::ScaleX(length) | Change::ScaleY(length) => *length == 0.0,
        Change::Matrix(matrix) => matrix.a * matrix.d == matrix.b * matrix.c,
        _ => false,
    }) || matches!(own.scale, Scale::Scale(across, down, _) if is_nothing(across, down))
}
