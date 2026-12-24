//! Airports someone might draw, for the tests.

use det::Rng;
use play::Design;
use play::design::{MAX_RUNWAYS, TerminalPlan};
use play::geom::{DM_PER_M, Point};

/// A place on the drawing page, on the airport or well off it.
fn somewhere(rng: &mut Rng) -> Point {
    let mut metres = |most: i64| {
        let up_to = u64::try_from(2 * most).unwrap();
        (i64::try_from(rng.below(up_to)).unwrap() - most) * DM_PER_M
    };
    (metres(4_000), metres(3_000))
}

/// An airport drawn at random: a terminal, up to three runways more than
/// the first, and each of them moved and stretched.
pub fn random(seed: u64) -> Design {
    let mut rng = Rng::new(seed);
    let plans = u64::try_from(TerminalPlan::ALL.len()).unwrap();
    let plan = TerminalPlan::ALL[usize::try_from(rng.below(plans)).unwrap()];
    let mut design = Design::default().with_terminal(plan);
    let most = u64::try_from(MAX_RUNWAYS).unwrap();
    for _ in 0..rng.below(most) {
        let (from, to) = (somewhere(&mut rng), somewhere(&mut rng));
        design = design.drawn(from, to).unwrap_or(design);
    }
    for i in 0..design.runways().count() {
        design = design.moved(i, somewhere(&mut rng)).unwrap_or(design);
        let eastern = rng.below(2) == 0;
        design = design.stretched(i, eastern, somewhere(&mut rng)).unwrap();
    }
    design
}
