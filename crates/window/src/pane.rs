// An added app in a window of another program, such as a pane of Happy Mask. That program owns the place, and how it lies
// among the others. What is in it is as closed as in a window of our own.

use std::ffi::c_void;

use anyhow::Result;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::view::{self, ENDED, Heard, IsYours, View};
use crate::{App, Holding};

// Told from inside the web view's own doings: send it on, and do nothing with it there.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    // Its page is there. Until then there is nothing to see but the colour it was given.
    Opened,
    // The person went into the page. Clicks there reach nobody else.
    Entered,
    // Something of it can be heard, or no longer.
    Plays(bool),
    // The page or the app stopped, and why in plain words. The pane stays until it is dropped.
    Broke(String),
}

pub struct How {
    // For a check: it goes on as if it could be seen when its window is on no screen.
    pub checking: bool,
    pub quiet: bool,
    // 0xRRGGBB, until its page has painted something.
    pub back: u32,
    pub tell: Box<dyn Fn(News)>,
    // Asked for each key that could be a shortcut, by Windows' number for it and whether it goes down. It is asked on this
    // thread and at that very moment. Yes, and the page never gets it.
    pub is_yours: IsYours,
}

pub struct Pane {
    // Closed first, so that the app is still there while its page goes.
    view: View,
    _holding: Option<Holding>,
}

impl Pane {
    // `host` is a window of the thread this is called on, which has to read its messages. All of the rest is called there too.
    pub fn open(host: isize, holding: Holding, how: How) -> Result<Self> {
        let app = holding.app().clone();
        Self::with(host, &app, Some(holding), how)
    }

    pub(crate) fn with(host: isize, app: &App, mut holding: Option<Holding>, how: How) -> Result<Self> {
        let (name, tell) = (app.name.clone(), how.tell);
        let how = view::How {
            checking: how.checking,
            quiet: how.quiet,
            back: how.back,
            may_save_files: true,
            tell: Box::new(move |heard| match heard {
                Heard::Opened => tell(News::Opened),
                Heard::Entered => tell(News::Entered),
                Heard::Plays(on) => tell(News::Plays(on)),
                Heard::Broke(why) => tell(News::Broke(why)),
                Heard::Ended => tell(News::Broke(format!("{name} stopped"))),
            }),
            is_yours: Some(how.is_yours),
            #[cfg(test)]
            check: None,
        };
        let view = View::open(HWND(host as *mut c_void), app, how)?;
        if let Some(holding) = &mut holding {
            let own = view.hears_at();
            holding.when_ended(move || {
                // SAFETY: nothing but a number goes along. Fails when the pane was closed, and then nobody has to know.
                let _ = unsafe { PostMessageW(Some(HWND(own as *mut c_void)), ENDED, WPARAM(0), LPARAM(0)) };
            });
        }
        Ok(Self { view, _holding: holding })
    }

    #[cfg(test)]
    pub fn title(&self) -> String {
        self.view.title()
    }

    // In real pixels. The host itself is moved and made bigger by whoever owns it.
    pub fn fit(&self, wide: i32, high: i32) {
        self.view.fit(wide, high);
    }

    // It rests while it isn't shown. The host is shown and hidden by whoever owns it.
    pub fn show(&self, on: bool) {
        self.view.show(on);
    }

    // At any time, also before its page is there.
    pub fn quiet(&self, on: bool) {
        self.view.quiet(on);
    }

    pub fn focus(&self) {
        self.view.focus();
    }
}
