// Adding, updating and removing an app, from the first step to the last. Whoever uses it shows what is said and passes
// on what the person answers.

use anyhow::{Context, Result, bail};

use crate::address::{self, Address};
use crate::apps::{App, Ready};
use crate::build::{self, Project, build};
use crate::check::check;
use crate::files::Files;
use crate::findings::{self, Report};
use crate::gather::gather;
use crate::get::GitHub;
use crate::get::finished::Finished;
use crate::home::Home;
use crate::icon::{self, Icon};
use crate::kind::{Kind, is_for_other_tools};
use crate::known::KnownList;
use crate::look::{Known, What, licence};
use crate::node::NodeSite;
use crate::recipes;
use crate::scanner::{Scan, scan};
use crate::theme::{self, Themes};
use crate::words::size;

pub trait Talk {
    fn say(&mut self, text: &str);
    fn ask(&mut self, question: &str) -> Result<String>;
}

pub struct Link {
    pub github: GitHub,
    pub known: KnownList,
    pub node: NodeSite,
    pub home: Home,
    pub themes: Themes,
}

impl Link {
    pub fn find() -> Result<Self> {
        Ok(Self {
            github: GitHub::default(),
            known: KnownList::default(),
            node: NodeSite::default(),
            home: Home::find()?,
            themes: Themes::find()?,
        })
    }

    pub fn add(&self, link: &str, talk: &mut dyn Talk) -> Result<()> {
        let _busy = self.home.while_busy()?;
        self.make(&address::read(link)?, None, talk)
    }

    pub fn update(&self, name: &str, talk: &mut dyn Talk) -> Result<()> {
        let _busy = self.home.while_busy()?;
        if let Some(theme) = self.themes.find_theme(name)? {
            return self.make(&theme.address(), Some(theme), talk);
        }
        let app = self.home.find_app(name)?;
        if !self.home.is_there(&app) {
            bail!("{} was removed, and only what it saved is still here. Add it again to use it", app.name);
        }
        self.make(&app.address(), Some(app), talk)
    }

    // The same steps in the same order for a new app and a new version: what was fine about the last one says nothing
    // about this one.
    fn make(&self, address: &Address, now: Option<App>, talk: &mut dyn Talk) -> Result<()> {
        let version = self.github.find(address)?;
        let finished = match &now {
            Some(App { ready: Some(_), .. }) => {
                let found = self.github.finished(&version, &address.rest)?;
                Some(found.context("its newest release has no finished program for Windows, so nothing was changed")?)
            }
            // Its files are never got for this: they can be many times the size of the program.
            None if version.folder.is_empty() && self.github.names(&version)?.is_some_and(|names| is_for_other_tools(&names)) => {
                self.github.finished(&version, &address.rest)?
            }
            _ => None,
        };
        let version = finished.as_ref().map_or(version, |finished| finished.version.clone());
        if let Some(now) = &now {
            let is_newest = match (&now.ready, &finished) {
                // A maker can put another file in the same release.
                (Some(ready), Some(finished)) => {
                    ready.release == finished.release
                        && finished.fingerprint.as_ref().is_none_or(|print| *print == ready.fingerprint)
                }
                _ => now.commit == version.commit,
            };
            if is_newest {
                let name = if self.themes.all()?.contains(now) { &now.id } else { &now.name };
                talk.say(&format!("{name} is already the newest version, from {}.", now.day));
                return Ok(());
            }
            if now.repo != 0 && now.repo != version.repo {
                bail!("another project has the name {}/{} now, so nothing was changed", now.owner, now.name);
            }
            talk.say(&format!("You have {} from {}. There is one from {}.", now.name, now.day, version.day));
            if now.owner != version.owner {
                talk.say(&format!("It has a new owner: it was {}, and is now {}.", now.owner, version.owner));
            }
        }
        let mut app = App::of(&version, &address.rest, &[]);
        if let Some(now) = &now {
            // Its folder and its saves go by the name it was added with.
            (app.id, app.name) = (now.id.clone(), now.name.clone());
        } else if self.home.all()?.iter().any(|one| one.id == app.id && self.home.is_there(one)) {
            bail!("{} is already there. Get its newest version with: bottle update {0}", app.name);
        }
        let _closed = self.home.while_closed(&app)?;
        if let Some(finished) = finished {
            return self.finish(app, finished, now.is_some(), talk);
        }

        talk.say(&format!("Getting {}/{} to read its files...\n", version.owner, version.name));
        let got = self.github.get(version, &self.home)?;
        talk.say(&format!("{got}\nLooking up its packages and scanning its files...\n"));
        let (look, check) = check(&got.files(), &got.version.folder, &self.known)?;
        talk.say(&format!("{look}\n{check}"));
        app.licence = look.licence.map(String::from);
        if check.is_harmful() {
            bail!("something in it is known to do harm, so nothing more was downloaded");
        }
        if now.is_none()
            && got.version.folder.is_empty()
            && !can_build(&look.what)
            && let Some(finished) = self.github.finished(&got.version, &address.rest)?
        {
            talk.say("Link can't build this one, but its maker has a finished program for Windows.");
            (app.commit, app.day) = (finished.version.commit.clone(), finished.version.day.clone());
            return self.finish(app, finished, false, talk);
        }
        let What::Known(what) = look.what else { bail!("Link doesn't know what this is, so it can't tell what it needs") };
        let was_theme = match &now {
            Some(now) => Some(self.themes.all()?.contains(now)),
            None => None,
        };
        if was_theme.is_some_and(|was| was != (what.part.kind == Kind::Theme)) {
            bail!("it was a theme and now it is an app, or the other way round, so nothing was changed");
        }
        if what.part.kind == Kind::Theme {
            if now.is_none() {
                app.id = self.themes.id(&app, &what.part.folder)?;
            }
            return self.dress(app, &Files::open(&got.files())?, &what.part.folder, talk);
        }
        let Some(("Node", asked)) = &what.needs.language else { bail!("Link can only get what a Node project needs so far") };
        let keeps_running = what.part.kind == Kind::Served;
        if !keeps_running && !matches!(what.part.kind, Kind::Page | Kind::Game) {
            bail!("Link can only build projects that have a page so far");
        }
        let node = self.node.pick(asked.as_deref())?;
        app.tools = Some(vec![format!("node/{node}")]);
        talk.say(&format!("Getting Node {node}..."));
        let node = self.node.get(&node, &self.home)?;
        talk.say("Getting its packages and scanning them. This can take minutes...\n");
        let folder = &what.part.folder;
        let gathered = gather(&Files::open(&got.files())?, folder, &node, &self.home)?;
        talk.say(&gathered.to_string());
        if matches!(gathered.scan, Scan::Found(_)) {
            self.home.tidy()?;
            bail!("something in its packages is known to do harm, so it wasn't built");
        }
        talk.say("Nothing in it has run. This is what was found, and it can't prove that there is nothing else.\n");
        for recipe in recipes::of(app.repo) {
            talk.say(&format!("{}\n", recipe.why));
        }
        let question = match keeps_running {
            true => {
                "Build it in a closed box, and run it there whenever it is open? It gets no internet and none of your files, and \
                     only its own window can reach it. Type yes: "
            }
            false => "Build it in a closed box, without internet and without your files? Type yes: ",
        };
        if !is(&talk.ask(question)?, "yes") {
            self.home.tidy()?;
            return not_wanted(now.is_some(), talk);
        }
        talk.say(&format!("Building {}...", app.name));
        let project = Project { files: &got.files(), folder, repo: app.repo, keeps_running };
        let built = build(&project, gathered, &node, &self.home, &app.box_name());
        let kept = built.and_then(|built| {
            let drawn = icon::find(&built.page, keeps_running);
            app.icon = Icon::of(drawn.as_ref());
            match built.start {
                Some((start, times)) => {
                    app.start = Some(start);
                    self.home.keep_program(&app, &built.page, &times)?;
                }
                None => self.home.keep(&app, &built.page)?,
            }
            self.home.keep_icon(&app, drawn.as_ref())?;
            self.home.keep_licence(&app, &got.files())
        });
        self.home.tidy()?;
        kept_or_not(kept, &app, now.is_some(), talk)
    }

    // One that its maker has already built. There is nothing in it to read, so this says less than for the others.
    fn finish(&self, mut app: App, finished: Finished, is_update: bool, talk: &mut dyn Talk) -> Result<()> {
        talk.say(&format!("Getting {}, {}, and scanning it...\n", finished.file, size(finished.bytes)));
        let taken = self.github.take(finished, &self.home)?;
        let (files, program) = (Files::open(&taken.files)?, taken.files.join(&taken.program));
        let ends =
            |end: &str| files.names().iter().filter(|name| name.to_lowercase().ends_with(end)).cloned().collect::<Vec<_>>();
        let look = findings::Look {
            scan: scan(&taken.files),
            signer: closed::signer(&program)?,
            programs: ends(".exe"),
            parts: ends(".dll").len(),
            licence: licence(&files),
        };
        talk.say(&Report(&taken, &look).to_string());
        if matches!(look.scan, Scan::Found(_)) {
            bail!("something in it is known to do harm, so it wasn't kept");
        }
        talk.say("Nothing in it has run. This is what was found, and it can't prove that there is nothing else.\n");
        if let Some(told) = recipes::told(app.repo) {
            talk.say(&format!("{}\n", told.why));
        }
        let question =
            "Keep it, and run it in a closed box whenever you open it? It gets no internet and none of your files. Type yes: ";
        if !is(&talk.ask(question)?, "yes") {
            return not_wanted(is_update, talk);
        }
        let drawn = icon::of_program(&program);
        app.icon = Icon::of(drawn.as_ref());
        app.licence = look.licence.map(String::from);
        app.ready = Some(Ready {
            program: taken.program.clone(),
            release: taken.finished.release.clone(),
            fingerprint: taken.fingerprint.clone(),
        });
        let kept = build::files(&taken.files).and_then(|times| {
            self.home.keep_program(&app, &taken.files, &times)?;
            self.home.keep_icon(&app, drawn.as_ref())?;
            self.home.keep_licence(&app, &self.home.page(&app))
        });
        kept_or_not(kept, &app, is_update, talk)
    }

    // Nothing in a theme ever runs, so there is nothing to say yes to.
    fn dress(&self, mut app: App, files: &Files, folder: &str, talk: &mut dyn Talk) -> Result<()> {
        app.tools = None;
        let theme = theme::read(files, folder)?;
        self.themes.put(&app, &theme)?;
        talk.say(&format!("Taken: {} colours and {} pictures. Nothing else in it was used.", theme.count, theme.pictures));
        if theme.videos > 0 {
            talk.say(&format!("Left out: {} short videos, which Bombers can't show yet.", theme.videos));
        }
        if !theme.broken.is_empty() {
            talk.say(&format!("Left out, because they can't be opened as pictures: {}", theme.broken.join(", ")));
        }
        talk.say(match theme.has_licence {
            true => "Its licence is kept with it.",
            false => "It has no licence, so its maker hasn't said that you may pass it on.",
        });
        if theme.pictures > 0 {
            talk.say(match theme.has_credits {
                true => "What its maker says about where the pictures are from is kept in credits.md.",
                false => "Its maker doesn't say where the pictures are from, so they may be somebody else's.",
            });
        }
        talk.say(&format!("It's in Bombers as {}. Bombers uses its colours, and doesn't show its pictures yet.", app.id));
        Ok(())
    }

    pub fn remove(&self, name: &str, talk: &mut dyn Talk) -> Result<()> {
        let _busy = self.home.while_busy()?;
        if let Some(theme) = self.themes.find_theme(name)? {
            if !is(&talk.ask(&format!("Remove the theme {}? Type yes: ", theme.id))?, "yes") {
                talk.say("Nothing was removed.");
                return Ok(());
            }
            self.themes.remove(&theme)?;
            talk.say(&format!("The theme {} is gone.", theme.id));
            return Ok(());
        }
        let app = self.home.find_app(name)?;
        let _closed = self.home.while_closed(&app)?;
        let (name, there, saved) = (&app.name, self.home.is_there(&app), self.home.has_saved(&app));
        let saves_too = match (there, saved) {
            (true, true) => {
                let said = talk.ask(&format!(
                    "Remove {name}, and what about what it saved, such as things you made in it?\n\
                     Type keep to leave that here for when you add it again, or delete to lose it for good: "
                ))?;
                if !is(&said, "keep") && !is(&said, "delete") {
                    talk.say("Nothing was removed.");
                    return Ok(());
                }
                is(&said, "delete")
            }
            (true, false) => {
                if !is(&talk.ask(&format!("Remove {name}? It hasn't saved anything. Type yes: "))?, "yes") {
                    talk.say("Nothing was removed.");
                    return Ok(());
                }
                true
            }
            (false, _) => {
                let asked =
                    format!("{name} was removed before, and what it saved is still here. Type delete to lose that for good: ");
                if !is(&talk.ask(&asked)?, "delete") {
                    talk.say("Nothing was removed.");
                    return Ok(());
                }
                true
            }
        };
        self.home.remove(&app, saves_too)?;
        self.home.tidy()?;
        talk.say(&match (saved, saves_too) {
            (true, false) => {
                format!("{name} is gone. What it saved is still here, and it finds that back when you add it again.")
            }
            (true, true) => format!("{name} is gone, and so is what it saved."),
            _ => format!("{name} is gone."),
        });
        Ok(())
    }
}

// What is built here: themes, and Node projects that have a page.
fn can_build(what: &What) -> bool {
    let page = |known: &Known| {
        matches!(known.part.kind, Kind::Page | Kind::Game | Kind::Served) && matches!(known.needs.language, Some(("Node", _)))
    };
    matches!(what, What::Known(known) if known.part.kind == Kind::Theme || page(known))
}

fn not_wanted(is_update: bool, talk: &mut dyn Talk) -> Result<()> {
    talk.say(match is_update {
        true => "Not updated. The version you had is still there.",
        false => "Not added, and nothing of it is kept.",
    });
    Ok(())
}

fn kept_or_not(kept: Result<()>, app: &App, is_update: bool, talk: &mut dyn Talk) -> Result<()> {
    kept.context(match is_update {
        true => "the new version couldn't be made, and the one you had is still there",
        false => "it couldn't be made, and nothing of it is kept",
    })?;
    talk.say(&match is_update {
        true => format!("{} is now the version from {}. What it saved is as it was.", app.name, app.day),
        false => format!("It's ready. Open it with: bottle open {}", app.name),
    });
    Ok(())
}

fn is(said: &str, word: &str) -> bool {
    said.trim().eq_ignore_ascii_case(word)
}

#[cfg(test)]
mod tests;
