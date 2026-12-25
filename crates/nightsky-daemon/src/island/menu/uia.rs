//! What Narrator and other screen readers read of the menu: a menu, its lines
//! as menu items in their places, what each can do, and which one has the
//! highlight, said as it moves.
//!
//! UI Automation asks from threads of its own, so nothing here touches the
//! menu itself: it reads a copy the menu leaves ([`Shared::show`]), and what a
//! reader asks for ([`Asked`]) waits for the menu's next turn.

#![allow(non_upper_case_globals, reason = "what Windows calls them")]

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{Error, IUnknown, Interface, Result, implement};

use super::model::{Line, Mark};

/// Wakes the menu's thread for what a reader asked.
pub(crate) const WM_ASKED: u32 = WM_APP + 2;

/// A rectangle on the screen, in pixels: left, top, width, height.
pub(crate) type Spot = [f64; 4];

/// The menu as it shows now.
#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    /// Goes up with each menu opened: an element of an earlier one is dead.
    pub turn: u32,
    pub open: bool,
    pub title: String,
    pub lines: Vec<Line>,
    /// Where the highlight is: a line's place on each card down to it.
    pub path: Vec<usize>,
    /// How many cards are open.
    pub depth: usize,
    /// The line each open card after the first came from, and where the lines
    /// of each card are.
    pub trail: Vec<usize>,
    pub cards: Vec<Spot>,
    pub rows: Vec<Vec<Spot>>,
}

impl Snapshot {
    fn line(&self, path: &[usize]) -> Option<&Line> {
        let (last, before) = path.split_last()?;
        let mut lines = &self.lines;
        for i in before {
            lines = lines.get(*i)?.sub.as_ref()?;
        }
        lines.get(*last)
    }

    fn children(&self, path: &[usize]) -> &[Line] {
        if path.is_empty() { &self.lines } else { self.line(path).and_then(|l| l.sub.as_deref()).unwrap_or_default() }
    }

    /// Whether the lines behind `path` are on show.
    fn shows(&self, path: &[usize]) -> bool {
        path.len() < self.depth && self.trail.get(..path.len()) == Some(path)
    }

    fn spot(&self, path: &[usize]) -> Option<Spot> {
        let Some((last, before)) = path.split_last() else { return self.cards.first().copied() };
        if !self.shows(before) {
            return None;
        }
        self.rows.get(before.len())?.get(*last).copied()
    }

    /// Where it comes among the lines that aren't separators, from 1, and how many there are.
    fn place(&self, path: &[usize]) -> (i32, i32) {
        let Some((last, before)) = path.split_last() else { return (0, 0) };
        let all = self.children(before);
        let real = |n: usize| all.iter().take(n).filter(|l| !l.is_separator()).count() as i32;
        (real(last + 1), real(all.len()))
    }

    /// The element one step away: its parent, a neighbour (separators passed
    /// over) or a child. An empty path is the menu itself.
    fn step(&self, path: &[usize], way: NavigateDirection) -> Option<Vec<usize>> {
        let child = |from: &[usize], found: Option<usize>| found.map(|i| from.iter().copied().chain([i]).collect::<Vec<_>>());
        if way == NavigateDirection_FirstChild || way == NavigateDirection_LastChild {
            if !path.is_empty() && !self.shows(path) {
                return None;
            }
            let all = self.children(path);
            let found = if way == NavigateDirection_FirstChild { all.iter().position(|l| !l.is_separator()) } else { all.iter().rposition(|l| !l.is_separator()) };
            return child(path, found);
        }
        let (last, before) = path.split_last()?;
        let all = self.children(before);
        match way {
            NavigateDirection_Parent => Some(before.to_vec()),
            NavigateDirection_NextSibling => child(before, (last + 1..all.len()).find(|&i| !all[i].is_separator())),
            NavigateDirection_PreviousSibling => child(before, (0..*last).rev().find(|&i| !all[i].is_separator())),
            _ => None,
        }
    }

    fn at(&self, x: f64, y: f64) -> Vec<usize> {
        let on = |r: &Spot| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3];
        for card in (0..self.depth.min(self.cards.len())).rev() {
            if !on(&self.cards[card]) {
                continue;
            }
            let before: Vec<usize> = self.trail.iter().take(card).copied().collect();
            let lines = self.children(&before);
            let found = self.rows.get(card).and_then(|rows| rows.iter().position(on)).filter(|&i| lines.get(i).is_some_and(|l| !l.is_separator()));
            return before.into_iter().chain(found).collect();
        }
        Vec::new()
    }
}

/// What a screen reader asked the menu to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Highlight,
    Choose,
    Expand,
    Collapse,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    pub turn: u32,
    pub path: Vec<usize>,
    pub what: What,
}

#[derive(Default)]
pub(crate) struct Shared {
    now: Mutex<Snapshot>,
    asked: Mutex<Vec<Asked>>,
    /// The menu's key window.
    hwnd: OnceLock<isize>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Shared {
    pub(crate) fn of(&self, hwnd: HWND) {
        let _ = self.hwnd.set(hwnd.0 as isize);
    }

    pub(crate) fn show(&self, s: Snapshot) {
        *locked(&self.now) = s;
    }

    pub(crate) fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *locked(&self.asked))
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd.get().copied().unwrap_or(0) as *mut _)
    }
}

/// The menu (an empty path) or one of its lines.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot, IInvokeProvider, IExpandCollapseProvider, IToggleProvider)]
struct Element {
    shared: Arc<Shared>,
    turn: u32,
    path: Vec<usize>,
}

fn gone() -> Error {
    Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

impl Element {
    fn made(shared: &Arc<Shared>, turn: u32, path: Vec<usize>) -> IRawElementProviderSimple {
        Element { shared: shared.clone(), turn, path }.into()
    }

    fn fragment(&self, path: Vec<usize>) -> Result<IRawElementProviderFragment> {
        Self::made(&self.shared, self.turn, path).cast()
    }

    /// The menu as it shows, if this element is still part of it.
    fn now(&self) -> Result<MutexGuard<'_, Snapshot>> {
        let s = locked(&self.shared.now);
        if !s.open || s.turn != self.turn || (!self.path.is_empty() && s.line(&self.path).is_none()) {
            return Err(gone());
        }
        Ok(s)
    }

    fn ask(&self, what: What) -> Result<()> {
        {
            let s = self.now()?;
            if what != What::Highlight && s.line(&self.path).is_none_or(|l| l.off) {
                return Err(Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
            }
        }
        locked(&self.shared.asked).push(Asked { turn: self.turn, path: self.path.clone(), what });
        // SAFETY: posts to the menu's own window; a stale one only fails.
        let _ = unsafe { PostMessageW(Some(self.shared.hwnd()), WM_ASKED, WPARAM(0), LPARAM(0)) };
        Ok(())
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let s = self.now()?;
        let has = s.line(&self.path).is_some_and(|l| match pattern {
            UIA_InvokePatternId => l.sub.is_none() && l.mark == Mark::None,
            UIA_ExpandCollapsePatternId => l.sub.is_some(),
            UIA_TogglePatternId => l.sub.is_none() && l.mark != Mark::None,
            _ => false,
        });
        drop(s);
        if has { Element::made(&self.shared, self.turn, self.path.clone()).cast() } else { Err(Error::empty()) }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let s = self.now()?;
        let line = s.line(&self.path);
        let text = |t: &str| if t.is_empty() { VARIANT::default() } else { VARIANT::from(t) };
        Ok(match property {
            UIA_ControlTypePropertyId => VARIANT::from(if line.is_some() { UIA_MenuItemControlTypeId.0 } else { UIA_MenuControlTypeId.0 }),
            UIA_NamePropertyId => match line {
                Some(l) if l.label.is_empty() => VARIANT::from(format!("Line {}", s.place(&self.path).0).as_str()),
                Some(l) => text(&l.label),
                None => text(&s.title),
            },
            UIA_AcceleratorKeyPropertyId => line.map_or_else(VARIANT::default, |l| text(&l.hint)),
            UIA_IsEnabledPropertyId => VARIANT::from(line.is_none_or(|l| !l.off)),
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(line.is_some()),
            UIA_HasKeyboardFocusPropertyId => VARIANT::from(if line.is_some() { s.path == self.path } else { s.path.is_empty() }),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(true),
            UIA_PositionInSetPropertyId if line.is_some() => VARIANT::from(s.place(&self.path).0),
            UIA_SizeOfSetPropertyId if line.is_some() => VARIANT::from(s.place(&self.path).1),
            UIA_IsOffscreenPropertyId => VARIANT::from(s.spot(&self.path).is_none_or(|r| r[2] <= 0.0)),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if !self.path.is_empty() {
            return Err(Error::empty());
        }
        // SAFETY: the menu's own window.
        unsafe { UiaHostProviderFromHwnd(self.shared.hwnd()) }
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let to = self.now()?.step(&self.path, way);
        // Up from the menu itself, its window answers.
        self.fragment(to.ok_or_else(Error::empty)?)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        if self.path.is_empty() {
            return Err(Error::empty());
        }
        let id: Vec<i32> = [UiaAppendRuntimeId as i32, self.turn as i32].into_iter().chain(self.path.iter().map(|i| *i as i32)).collect();
        // SAFETY: a new array of that many numbers, given to the caller.
        unsafe {
            let array = SafeArrayCreateVector(VT_I4, 0, id.len() as u32);
            if array.is_null() {
                return Err(Error::from_hresult(windows::Win32::Foundation::E_OUTOFMEMORY));
            }
            for (i, v) in id.iter().enumerate() {
                SafeArrayPutElement(array, &(i as i32), (v as *const i32).cast())?;
            }
            Ok(array)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let r = self.now()?.spot(&self.path).unwrap_or_default();
        Ok(UiaRect { left: r[0], top: r[1], width: r[2], height: r[3] })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        self.ask(What::Highlight)
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Element::made(&self.shared, self.turn, Vec::new()).cast()
    }
}

impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let path = self.now()?.at(x, y);
        self.fragment(path)
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let path = self.now()?.path.clone();
        self.fragment(path)
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.ask(What::Choose)
    }
}

impl IExpandCollapseProvider_Impl for Element_Impl {
    fn Expand(&self) -> Result<()> {
        self.ask(What::Expand)
    }

    fn Collapse(&self) -> Result<()> {
        self.ask(What::Collapse)
    }

    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        Ok(if self.now()?.shows(&self.path) { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed })
    }
}

impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.ask(What::Choose)
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if self.now()?.line(&self.path).is_some_and(|l| l.mark != Mark::None) { ToggleState_On } else { ToggleState_Off })
    }
}

/// Answers a window's `WM_GETOBJECT` with the menu, while it's open.
pub(crate) fn answer(shared: &Arc<Shared>, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if lparam.0 as i32 != UiaRootObjectId {
        return None;
    }
    let turn = {
        let s = locked(&shared.now);
        s.open.then_some(s.turn)?
    };
    let root = Element::made(shared, turn, Vec::new());
    // SAFETY: an answer to the message this window is handling.
    Some(unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &root) })
}

/// What a screen reader is told as it happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Opened,
    Moved,
    Closed,
}

/// Tells screen readers, if one listens. From a thread of its own: the call
/// can wait on the reader, and the menu's thread never waits on another program.
pub(crate) fn tell(shared: &Arc<Shared>, event: Event) {
    type Word = (Arc<Shared>, u32, Vec<usize>, Event);
    static LANE: OnceLock<Option<Mutex<Sender<Word>>>> = OnceLock::new();
    // SAFETY: a plain query.
    if !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    let (turn, path) = {
        let s = locked(&shared.now);
        (s.turn, s.path.clone())
    };
    let lane = LANE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Word>();
        let spawned = std::thread::Builder::new().name("menu reader".into()).spawn(move || {
            for (shared, turn, path, event) in rx {
                let (path, id) = match event {
                    Event::Opened => (Vec::new(), UIA_MenuOpenedEventId),
                    Event::Moved => (path, UIA_AutomationFocusChangedEventId),
                    Event::Closed => (Vec::new(), UIA_MenuClosedEventId),
                };
                let element = Element::made(&shared, turn, path);
                // SAFETY: an element of our own.
                let _ = unsafe { UiaRaiseAutomationEvent(&element, id) };
            }
        });
        spawned.ok().map(|_| Mutex::new(tx))
    });
    if let Some(tx) = lane {
        let _ = locked(tx).send((shared.clone(), turn, path, event));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Snapshot {
        let lines = vec![Line::new(1, "Open"), Line::separator(), Line::new(2, "More").behind(vec![Line::new(21, "One"), Line::new(22, "Two").off(true)]), Line::new(3, "On").tick(true)];
        let row = |x: f64, y: f64| [x, y, 100.0, 30.0];
        Snapshot {
            turn: 4,
            open: true,
            title: "Made up".into(),
            lines,
            path: vec![2, 1],
            depth: 2,
            trail: vec![2],
            cards: vec![[0.0, 0.0, 100.0, 110.0], [97.0, 40.0, 100.0, 70.0]],
            rows: vec![vec![row(0.0, 5.0), [0.0, 35.0, 100.0, 9.0], row(0.0, 44.0), row(0.0, 74.0)], vec![row(97.0, 45.0), row(97.0, 75.0)]],
        }
    }

    fn made(path: &[usize]) -> (Arc<Shared>, IRawElementProviderSimple) {
        let shared = Arc::new(Shared::default());
        shared.show(sample());
        let e = Element::made(&shared, 4, path.to_vec());
        (shared, e)
    }

    fn text(e: &IRawElementProviderSimple, p: UIA_PROPERTY_ID) -> String {
        unsafe { e.GetPropertyValue(p) }.unwrap().to_string()
    }

    fn number(e: &IRawElementProviderSimple, p: UIA_PROPERTY_ID) -> i32 {
        i32::try_from(&unsafe { e.GetPropertyValue(p) }.unwrap()).unwrap()
    }

    fn yes(e: &IRawElementProviderSimple, p: UIA_PROPERTY_ID) -> bool {
        bool::try_from(&unsafe { e.GetPropertyValue(p) }.unwrap()).unwrap()
    }

    #[test]
    fn each_line_says_its_name_its_place_and_whether_it_can_be_chosen() {
        let (_s, root) = made(&[]);
        assert_eq!(text(&root, UIA_NamePropertyId), "Made up");
        assert_eq!(number(&root, UIA_ControlTypePropertyId), UIA_MenuControlTypeId.0);
        let (_s, more) = made(&[2]);
        assert_eq!(text(&more, UIA_NamePropertyId), "More");
        assert_eq!(number(&more, UIA_ControlTypePropertyId), UIA_MenuItemControlTypeId.0);
        assert_eq!((number(&more, UIA_PositionInSetPropertyId), number(&more, UIA_SizeOfSetPropertyId)), (2, 3), "separators aren't counted");
        let (_s, two) = made(&[2, 1]);
        assert!(!yes(&two, UIA_IsEnabledPropertyId) && yes(&two, UIA_HasKeyboardFocusPropertyId));
        assert!(!yes(&more, UIA_HasKeyboardFocusPropertyId));
    }

    #[test]
    fn a_reader_can_walk_the_whole_menu() {
        let s = sample();
        assert_eq!(s.step(&[], NavigateDirection_FirstChild), Some(vec![0]));
        assert_eq!(s.step(&[0], NavigateDirection_NextSibling), Some(vec![2]), "past the separator");
        assert_eq!(s.step(&[2], NavigateDirection_PreviousSibling), Some(vec![0]));
        assert_eq!(s.step(&[2], NavigateDirection_LastChild), Some(vec![2, 1]));
        assert_eq!(s.step(&[2, 1], NavigateDirection_Parent), Some(vec![2]));
        assert_eq!(s.step(&[2], NavigateDirection_Parent), Some(Vec::new()));
        assert_eq!(s.step(&[3], NavigateDirection_NextSibling), None);
        assert_eq!(s.step(&[0], NavigateDirection_FirstChild), None);
        let shut = Snapshot { depth: 1, trail: Vec::new(), path: vec![2], ..s.clone() };
        assert_eq!(shut.step(&[2], NavigateDirection_FirstChild), None, "what's behind it isn't there until it opens");
        assert_eq!(shut.spot(&[2, 0]), None);
        assert_eq!(s.at(150.0, 80.0), [2, 1]);
        assert_eq!(s.at(50.0, 10.0), [0]);
        assert_eq!(s.at(50.0, 38.0), Vec::<usize>::new());
        assert_eq!(s.at(900.0, 900.0), Vec::<usize>::new());
    }

    #[test]
    fn what_a_line_can_do_is_offered_and_what_is_asked_waits_for_the_menu() {
        let (s, open) = made(&[0]);
        let invoke: IInvokeProvider = unsafe { open.GetPatternProvider(UIA_InvokePatternId) }.unwrap().cast().unwrap();
        unsafe { invoke.Invoke() }.unwrap();
        assert_eq!(s.asked(), [Asked { turn: 4, path: vec![0], what: What::Choose }]);
        assert!(s.asked().is_empty());
        assert!(unsafe { open.GetPatternProvider(UIA_ExpandCollapsePatternId) }.is_err());
        let (s, more) = made(&[2]);
        assert!(unsafe { more.GetPatternProvider(UIA_InvokePatternId) }.is_err());
        let expand: IExpandCollapseProvider = unsafe { more.GetPatternProvider(UIA_ExpandCollapsePatternId) }.unwrap().cast().unwrap();
        assert_eq!(unsafe { expand.ExpandCollapseState() }.unwrap(), ExpandCollapseState_Expanded);
        unsafe { expand.Collapse() }.unwrap();
        assert_eq!(s.asked()[0].what, What::Collapse);
        let (_s, on) = made(&[3]);
        let toggle: IToggleProvider = unsafe { on.GetPatternProvider(UIA_TogglePatternId) }.unwrap().cast().unwrap();
        assert_eq!(unsafe { toggle.ToggleState() }.unwrap(), ToggleState_On);
        // A greyed line refuses.
        let (s, two) = made(&[2, 1]);
        let invoke: IInvokeProvider = unsafe { two.GetPatternProvider(UIA_InvokePatternId) }.unwrap().cast().unwrap();
        assert!(unsafe { invoke.Invoke() }.is_err() && s.asked().is_empty());
    }

    #[test]
    fn a_line_of_a_menu_that_closed_is_gone() {
        let (s, open) = made(&[0]);
        s.show(Snapshot { turn: 5, ..sample() });
        let err = unsafe { open.GetPropertyValue(UIA_NamePropertyId) }.unwrap_err();
        assert_eq!(err.code().0, UIA_E_ELEMENTNOTAVAILABLE as i32);
        s.show(Snapshot::default());
        assert!(unsafe { open.GetPropertyValue(UIA_NamePropertyId) }.is_err());
    }
}
