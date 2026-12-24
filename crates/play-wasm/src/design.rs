//! The airport the user designs, for the drawing page. See `play::Design`.

use wasm_bindgen::prelude::{JsError, wasm_bindgen};

use crate::{Layout, TerminalPlan, TrafficLevel};

/// A runway of a design, in metres from the middle of the terminal.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesignRunway {
    /// How far east its middle is.
    #[wasm_bindgen(js_name = alongM)]
    pub along_m: i32,
    /// How far north it is.
    #[wasm_bindgen(js_name = outM)]
    pub out_m: i32,
    /// Its length.
    #[wasm_bindgen(js_name = lengthM)]
    pub length_m: i32,
}

/// An airport the user designed, always one that can be played. Nothing
/// changes a design: each change gives another. Points are decimetres east
/// and north of the middle of the terminal, as in [`Layout`].
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Design {
    inner: play::Design,
}

/// A change that `play` made, or the reason it didn't.
fn changed(change: Result<play::Design, &'static str>) -> Result<Design, JsError> {
    change.map(|inner| Design { inner }).map_err(JsError::new)
}

impl Design {
    pub(crate) fn site(&self) -> play::Site {
        self.inner.into()
    }
}

#[wasm_bindgen]
impl Design {
    /// The design the drawing page opens on.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The design with this code.
    ///
    /// # Errors
    /// If there is none.
    pub fn parse(code: &str) -> Result<Design, JsError> {
        changed(play::Design::parse(code))
    }

    /// Its code: the same for the same airport, and fit for an address.
    #[must_use]
    pub fn code(&self) -> String {
        self.inner.code()
    }

    /// Its terminal.
    #[must_use]
    pub fn terminal(&self) -> TerminalPlan {
        self.inner.terminal().into()
    }

    /// Its runways, from north to south.
    #[must_use]
    pub fn runways(&self) -> Vec<DesignRunway> {
        self.inner
            .runways()
            .map(|r| DesignRunway {
                along_m: r.along_m,
                out_m: r.out_m,
                length_m: r.length_m,
            })
            .collect()
    }

    /// The same runways round another terminal.
    #[wasm_bindgen(js_name = withTerminal)]
    #[must_use]
    pub fn with_terminal(&self, terminal: TerminalPlan) -> Design {
        Design {
            inner: self.inner.with_terminal(terminal.into()),
        }
    }

    /// The same airport with a runway drawn from one point to another.
    ///
    /// # Errors
    /// If there is no room for it.
    pub fn drawn(&self, x: i32, y: i32, to_x: i32, to_y: i32) -> Result<Design, JsError> {
        let (from, to) = ((x.into(), y.into()), (to_x.into(), to_y.into()));
        changed(self.inner.drawn(from, to))
    }

    /// The same airport with the middle of runway `runway` near a point.
    ///
    /// # Errors
    /// If there is no room for it, or no such runway.
    pub fn moved(&self, runway: usize, x: i32, y: i32) -> Result<Design, JsError> {
        self.check(runway)?;
        changed(self.inner.moved(runway, (x.into(), y.into())))
    }

    /// The same airport with the eastern end of runway `runway`, or the
    /// western, near a point.
    ///
    /// # Errors
    /// If there is no such runway.
    pub fn stretched(
        &self,
        runway: usize,
        eastern: bool,
        x: i32,
        y: i32,
    ) -> Result<Design, JsError> {
        self.check(runway)?;
        changed(self.inner.stretched(runway, eastern, (x.into(), y.into())))
    }

    /// The same airport without runway `runway`.
    ///
    /// # Errors
    /// If it is the only one, or there is no such runway.
    pub fn without(&self, runway: usize) -> Result<Design, JsError> {
        self.check(runway)?;
        changed(self.inner.without(runway))
    }

    /// Where no runway may go, or where runway `moving` may not: the south
    /// and north edge of each band in turn.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn taken(&self, moving: Option<usize>) -> Vec<i32> {
        let moving = moving.filter(|&i| i < self.inner.runways().count());
        let bands = self.inner.taken(moving);
        let edges = bands.into_iter().flat_map(|(south, north)| [south, north]);
        edges
            .map(|dm| i32::try_from(dm).expect("a few kilometres"))
            .collect()
    }

    /// The furthest north or south of the terminal that any runway may be.
    #[wasm_bindgen(js_name = furthestOut)]
    #[must_use]
    pub fn furthest_out() -> i32 {
        play::design::MOST_OUT_M * 10
    }

    /// The layout of the airport, as its session would give it.
    #[must_use]
    pub fn layout(&self) -> Layout {
        play::view::Layout::of(&self.site().scene()).into()
    }

    /// What it comes to, such as "48 gates and 2 runways".
    #[must_use]
    pub fn words(&self) -> String {
        self.inner.words()
    }

    /// Which planes its longest runway is long enough for, in words.
    #[wasm_bindgen(js_name = planesWords)]
    #[must_use]
    pub fn planes_words(&self) -> String {
        self.inner.planes_words()
    }

    /// How busy it is at `level`, in words.
    #[wasm_bindgen(js_name = trafficWords)]
    #[must_use]
    pub fn traffic_words(&self, level: TrafficLevel) -> String {
        play::demand::traffic_words(self.site(), level.into())
    }

    fn check(&self, runway: usize) -> Result<(), JsError> {
        if runway < self.inner.runways().count() {
            Ok(())
        } else {
            Err(JsError::new("There is no such runway"))
        }
    }
}
