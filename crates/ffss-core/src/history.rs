//! The changes made to files in one run of the app, kept as a tree, so
//! that each of them can be undone and done again, however many there
//! are.
//!
//! Each change is a [`Step`]. A step is put under the step the files
//! were at when it was made, and the files are then at the new step:
//! the cursor ([`History::at`]). Undoing goes to the step above, doing
//! again goes to one below. A change made after some were undone gets a
//! branch of its own beside them, and nothing is thrown away: the steps
//! that were undone stay where they were and can be gone back to, as in
//! the undo tree of vim.
//!
//! The tree only knows which job takes a step back ([`Outcome::undo`] of
//! the job that made it). Running that job says in turn which job does
//! the step again, and so on back and forth. So this module moves no
//! file: it says which job is next on the way to a step ([`Next`]), the
//! app runs it as any other task, and tells how it ended
//! ([`History::finished`]).
//!
//! A step with no job to take it back, such as a delete for good, stays
//! in the tree as one that cannot be undone. The way to another step
//! goes past it and leaves the files it changed as they are.
//!
//! The disk does not belong to the app: other programs change files
//! too. A step is therefore not a state the disk is known to be in. It
//! is one change, and the job that undoes it looks at the disk itself
//! and replaces nothing that is there.
//!
//! [`Outcome::undo`]: crate::ops::Outcome::undo

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::kept;
use crate::ops::Job;

/// Which way a step is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Undo,
    Redo,
}

/// One change to files, where it is in the tree, and how it is taken
/// back or done again.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    /// What it did: `Move 3 items to docs`.
    pub title: String,
    /// When it was done first.
    pub when: SystemTime,
    /// The step it was made after. Only the start has none.
    pub parent: Option<usize>,
    /// The steps made after it, in the order they were made.
    pub children: Vec<usize>,
    /// The one of `children` that was gone to or come from last: where
    /// doing again leads.
    last: Option<usize>,
    /// Whether it is undone now.
    undone: bool,
    /// The job that undoes it, or does it again when it is undone.
    other_way: Option<Job>,
    /// Whether the files kept for it were let go of, to make room: it
    /// stays as it is from then on.
    freed: bool,
}

impl Step {
    /// Whether it is undone now.
    pub fn is_undone(&self) -> bool {
        self.undone
    }

    /// Whether it was done and nothing takes it back: a delete for
    /// good, or a copy that replaced files where none are kept.
    pub fn is_final(&self) -> bool {
        !self.undone && self.other_way.is_none() && self.parent.is_some()
    }

    /// Whether it was undone and nothing does it again.
    pub fn is_lost(&self) -> bool {
        self.undone && self.other_way.is_none()
    }

    /// Whether it cannot be taken the other way because the files kept
    /// for that were let go of, to make room.
    pub fn is_freed(&self) -> bool {
        self.freed
    }

    /// The kept things that taking it the other way needs: each by the
    /// folder of its own among the kept files.
    fn held(&self) -> Vec<PathBuf> {
        match &self.other_way {
            Some(Job::Restore(pairs)) => (pairs.iter())
                .filter_map(|(now, _)| kept::slot_of(now))
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// A job to run on the way to a step, and what it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    /// The step that the job undoes or does again.
    pub step: usize,
    pub way: Way,
    pub job: Job,
}

/// What comes next on the way to a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Run this job, say how it ended, and ask again.
    Run(Move),
    /// The cursor is at the step.
    There,
    /// This step is in the way: it was undone and cannot be done again.
    Stuck(usize),
}

/// One line of the tree as it is drawn: a step, the newest first, and
/// the lines of the branches beside it. Each branch runs down a lane
/// of its own, lane 0 the leftmost, until it reaches the step it
/// started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub step: usize,
    /// The lane the step is in.
    pub lane: usize,
    /// Whether a line comes down to it in its lane, from a step made
    /// after it.
    pub above: bool,
    /// Whether a line goes on down from it, to the step it was made
    /// after.
    pub below: bool,
    /// The other lanes whose lines end at this step: branches that
    /// started from it.
    pub joins: Vec<usize>,
    /// The lanes whose lines pass this line by.
    pub through: Vec<usize>,
}

/// The tree of the changes, and the step the files are at.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct History {
    /// In the order they were made. The first is the start, before any
    /// change.
    steps: Vec<Step>,
    at: usize,
}

impl Default for History {
    fn default() -> History {
        History::new()
    }
}

impl History {
    pub fn new() -> History {
        History {
            steps: vec![Step {
                title: "Start".to_owned(),
                when: SystemTime::now(),
                parent: None,
                children: Vec::new(),
                last: None,
                undone: false,
                other_way: None,
                freed: false,
            }],
            at: 0,
        }
    }

    /// The step the files are at. 0 is the start.
    pub fn at(&self) -> usize {
        self.at
    }

    /// All steps in the order they were made, the start first. A step
    /// is named by its place in this list.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The tree as lines to draw, the step made last first.
    pub fn rows(&self) -> Vec<Row> {
        // The step that the line in each lane leads down to.
        let mut lanes: Vec<Option<usize>> = Vec::new();
        let mut rows = Vec::with_capacity(self.steps.len());
        // A step is made after the one it is under, so going back
        // through them meets every branch before the step it is from.
        for step in (0..self.steps.len()).rev() {
            let mut mine = (0..lanes.len()).filter(|lane| lanes[*lane] == Some(step));
            let (lane, above) = match mine.next() {
                Some(lane) => (lane, true),
                None => {
                    let free = lanes.iter().position(Option::is_none);
                    (free.unwrap_or(lanes.len()), false)
                }
            };
            let joins: Vec<usize> = mine.collect();
            for join in &joins {
                lanes[*join] = None;
            }
            if lane == lanes.len() {
                lanes.push(None);
            }
            let parent = self.steps[step].parent;
            lanes[lane] = parent;
            let through = (0..lanes.len())
                .filter(|other| *other != lane && lanes[*other].is_some())
                .collect();
            while lanes.last() == Some(&None) {
                lanes.pop();
            }
            rows.push(Row {
                step,
                lane,
                above,
                below: parent.is_some(),
                joins,
                through,
            });
        }
        rows
    }

    /// Whether it is a tree as [`History::record`] builds one: what is
    /// read from a file may be anything.
    pub fn is_sound(&self) -> bool {
        let n = self.steps.len();
        let step_is_sound = |(id, step): (usize, &Step)| {
            let under = match step.parent {
                None => id == 0,
                Some(parent) => parent < id && self.steps[parent].children.contains(&id),
            };
            let over = |child: &usize| *child < n && self.steps[*child].parent == Some(id);
            under && step.children.iter().all(over) && step.last.is_none_or(|l| over(&l))
        };
        n > 0 && self.at < n && self.steps.iter().enumerate().all(step_is_sound)
    }

    /// Forgets the steps made before `before`, and says which kept
    /// things nothing needs any more. The steps that stay and were made
    /// after a forgotten one start from the start. An undone step
    /// whose own start is forgotten goes too, with all made after it:
    /// what the files were like when it was done is not known any more.
    pub fn forget(&mut self, before: SystemTime) -> Vec<PathBuf> {
        let n = self.steps.len();
        let mut gone = vec![false; n];
        for id in 1..n {
            let step = &self.steps[id];
            let parent = step.parent.unwrap_or(0);
            let cut_off = gone[parent] && (step.undone || self.steps[parent].undone);
            gone[id] = step.when < before || cut_off;
        }
        if !gone.contains(&true) {
            return Vec::new();
        }
        let mut new_id = vec![0; n];
        let mut next = 0;
        for id in 0..n {
            new_id[id] = next;
            next += usize::from(!gone[id]);
        }
        let stays = |id: &usize| !gone[*id];
        let mut free = Vec::new();
        let mut steps: Vec<Step> = Vec::with_capacity(next);
        for (id, mut step) in std::mem::take(&mut self.steps).into_iter().enumerate() {
            if gone[id] {
                free.extend(step.held());
                continue;
            }
            // What it was made after is forgotten: it starts from the start.
            let moved = step.parent.is_some_and(|parent| gone[parent]);
            step.parent = step.parent.map(|parent| match moved {
                true => 0,
                false => new_id[parent],
            });
            if moved {
                steps[0].children.push(new_id[id]);
            }
            step.children = (step.children.iter().filter(|c| stays(c)))
                .map(|child| new_id[*child])
                .collect();
            step.last = step.last.filter(stays).map(|last| new_id[last]);
            steps.push(step);
        }
        steps[0].children.sort_unstable();
        self.at = match gone[self.at] {
            true => 0,
            false => new_id[self.at],
        };
        self.steps = steps;
        // A kept thing that a step which stays needs too is not free.
        let needed: HashSet<PathBuf> = self.steps.iter().flat_map(Step::held).collect();
        free.retain(|slot| !needed.contains(slot));
        free
    }

    /// How many steps are undone and how many are done again on the
    /// way from the cursor to the step `to`.
    pub fn way_to(&self, to: usize) -> (usize, usize) {
        let line = |mut id: usize| {
            let mut line = vec![id];
            while let Some(parent) = self.steps.get(id).and_then(|step| step.parent) {
                line.push(parent);
                id = parent;
            }
            line
        };
        let (up, down) = (line(self.at), line(to));
        let moves = |step: &usize, undone: bool| {
            let step = &self.steps[*step];
            step.undone == undone && step.other_way.is_some()
        };
        let undo = up.iter().filter(|id| !down.contains(id));
        let redo = down.iter().filter(|id| !up.contains(id));
        (
            undo.filter(|id| moves(id, false)).count(),
            redo.filter(|id| moves(id, true)).count(),
        )
    }

    /// Notes a change that was just made, as a new step under the
    /// cursor, and moves the cursor to it. `undo` is the job that takes
    /// it back, when one does.
    pub fn record(&mut self, title: String, undo: Option<Job>) -> usize {
        let id = self.steps.len();
        self.steps.push(Step {
            title,
            when: SystemTime::now(),
            parent: Some(self.at),
            children: Vec::new(),
            last: None,
            undone: false,
            other_way: undo,
            freed: false,
        });
        let parent = &mut self.steps[self.at];
        parent.children.push(id);
        parent.last = Some(id);
        self.at = id;
        id
    }

    /// The step that Undo takes back: the nearest one at or above the
    /// cursor that can be taken back.
    pub fn to_undo(&self) -> Option<usize> {
        let mut id = self.at;
        loop {
            let step = &self.steps[id];
            if !step.undone && step.other_way.is_some() {
                return Some(id);
            }
            id = step.parent?;
        }
    }

    /// The step that Redo does again: the nearest undone one below the
    /// cursor, on the branch that was used last.
    pub fn to_redo(&self) -> Option<usize> {
        let mut id = self.steps[self.at].last?;
        loop {
            let step = &self.steps[id];
            if step.undone {
                return Some(id);
            }
            id = step.last?;
        }
    }

    /// The step made just before the one the cursor is at, and the one
    /// made just after it, on whatever branch: going through these
    /// reaches every step there is.
    pub fn earlier(&self) -> Option<usize> {
        self.at.checked_sub(1)
    }

    pub fn later(&self) -> Option<usize> {
        Some(self.at + 1).filter(|id| *id < self.steps.len())
    }

    /// What is next on the way from the cursor to the step `to`: up to
    /// where their branches part, undoing, and down from there, doing
    /// again. The cursor moves past steps that need no job.
    pub fn toward(&mut self, to: usize) -> Next {
        loop {
            if self.at == to || to >= self.steps.len() {
                return Next::There;
            }
            match self.below(to) {
                // Down, to the step under the cursor that leads to it.
                Some(id) => {
                    let step = &self.steps[id];
                    match (&step.other_way, step.undone) {
                        (Some(job), true) => {
                            return Next::Run(Move {
                                step: id,
                                way: Way::Redo,
                                job: job.clone(),
                            });
                        }
                        (None, true) => return Next::Stuck(id),
                        // It is done already: a step that cannot be
                        // undone, which was gone past on the way up.
                        (_, false) => self.go(id, id),
                    }
                }
                // Up.
                None => {
                    let id = self.at;
                    let step = &self.steps[id];
                    if let (Some(job), false) = (&step.other_way, step.undone) {
                        return Next::Run(Move {
                            step: id,
                            way: Way::Undo,
                            job: job.clone(),
                        });
                    }
                    // Nothing takes it back, so it is left as it is.
                    let Some(parent) = step.parent else {
                        return Next::There;
                    };
                    self.go(parent, id);
                }
            }
        }
    }

    /// Takes in how the job of a move ended. `moved` says whether it
    /// did anything; `other_way` is the job that undoes what it did
    /// ([`Outcome::undo`](crate::ops::Outcome::undo)), which takes the
    /// step the other way from now on.
    ///
    /// A job that did nothing leaves the step and the cursor as they
    /// were. One that did only a part counts as done: `other_way` then
    /// takes back that part.
    pub fn finished(&mut self, step: usize, way: Way, moved: bool, other_way: Option<Job>) {
        let Some(parent) = self.steps.get(step).and_then(|s| s.parent) else {
            return;
        };
        if !moved {
            return;
        }
        self.steps[step].undone = way == Way::Undo;
        self.steps[step].other_way = other_way;
        self.steps[parent].last = Some(step);
        // The cursor follows, unless a change made meanwhile moved it.
        match way {
            Way::Undo if self.at == step => self.at = parent,
            Way::Redo if self.at == parent => self.at = step,
            _ => {}
        }
    }

    /// Lets go of kept files until those of each disk take no more room
    /// than `limits` allow, given what they take now (`usage`). Returns
    /// the kept things to take away ([`kept::free`]) and how many steps
    /// gave theirs up: those can no longer be undone, or done again.
    ///
    /// What no step needs goes first. Then the steps that are undone,
    /// the oldest first: they are on branches that were left, or wait
    /// to be done again. Then the steps that are done, the oldest
    /// first, so that the newest changes can be undone the longest.
    ///
    /// Call it only while no job runs: a job keeps files that no step
    /// knows of until it is over.
    pub fn make_room(
        &mut self,
        usage: &[kept::Usage],
        limits: &kept::Limits,
    ) -> (Vec<PathBuf>, usize) {
        let mut free = Vec::new();
        let mut gave_up = 0;
        for disk in usage {
            let Some(allowed) = limits.allowed(disk.bytes, disk.free) else {
                continue;
            };
            let mut left = disk.bytes;
            if left <= allowed {
                continue;
            }
            let needed: HashSet<PathBuf> = self.steps.iter().flat_map(Step::held).collect();
            for (slot, bytes) in &disk.slots {
                if *bytes > 0 && !needed.contains(slot) {
                    left -= bytes;
                    free.push(slot.clone());
                }
            }
            let order = (0..self.steps.len()).filter(|id| self.steps[*id].undone);
            let order = order.chain((0..self.steps.len()).filter(|id| !self.steps[*id].undone));
            for id in order.collect::<Vec<_>>() {
                if left <= allowed {
                    break;
                }
                let held = self.steps[id].held();
                let here: u64 = held.iter().filter_map(|slot| disk.slots.get(slot)).sum();
                if here == 0 {
                    continue;
                }
                left = left.saturating_sub(here);
                self.steps[id].other_way = None;
                self.steps[id].freed = true;
                gave_up += 1;
                free.extend(held);
            }
        }
        (free, gave_up)
    }

    /// Moves the cursor to `to`, a step beside `branch` or `branch`
    /// itself, and notes that this branch was used last.
    fn go(&mut self, to: usize, branch: usize) {
        if let Some(parent) = self.steps[branch].parent {
            self.steps[parent].last = Some(branch);
        }
        self.at = to;
    }

    /// The step right under the cursor on the way down to `to`, if `to`
    /// is under the cursor.
    fn below(&self, to: usize) -> Option<usize> {
        let mut id = to;
        loop {
            let parent = self.steps[id].parent?;
            if parent == self.at {
                return Some(id);
            }
            id = parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use super::*;

    /// A job that stands for "take step `n` back" (`redo` false) or
    /// "do step `n` again".
    fn job(n: usize, redo: bool) -> Job {
        Job::Trash(vec![PathBuf::from(format!("{n}-{redo}"))])
    }

    /// A history beside what its jobs would have done: the steps that
    /// are done now.
    struct Model {
        history: History,
        done: BTreeSet<usize>,
    }

    impl Model {
        fn new() -> Model {
            Model {
                history: History::new(),
                done: BTreeSet::new(),
            }
        }

        fn record(&mut self) -> usize {
            let id = self.history.steps().len();
            self.done.insert(id);
            self.history
                .record(format!("step {id}"), Some(job(id, false)))
        }

        /// Runs the jobs on the way to `to`, each of which works.
        fn go(&mut self, to: usize) -> Next {
            loop {
                match self.history.toward(to) {
                    Next::Run(m) => {
                        assert_eq!(m.job, job(m.step, m.way == Way::Redo));
                        match m.way {
                            Way::Undo => assert!(self.done.remove(&m.step)),
                            Way::Redo => assert!(self.done.insert(m.step)),
                        }
                        let back = job(m.step, m.way == Way::Undo);
                        self.history.finished(m.step, m.way, true, Some(back));
                    }
                    end => return end,
                }
            }
        }

        fn undo(&mut self) -> bool {
            let Some(step) = self.history.to_undo() else {
                return false;
            };
            let above = self.history.steps()[step].parent.unwrap();
            self.go(above) == Next::There
        }

        fn redo(&mut self) -> bool {
            match self.history.to_redo() {
                Some(step) => self.go(step) == Next::There,
                None => false,
            }
        }

        /// The steps from the start down to `id`, without the start.
        fn line_to(&self, id: usize) -> BTreeSet<usize> {
            let mut line = BTreeSet::new();
            let mut id = id;
            while let Some(parent) = self.history.steps()[id].parent {
                line.insert(id);
                id = parent;
            }
            line
        }

        /// What is done is the line from the start to the cursor.
        fn check(&self) {
            assert_eq!(self.done, self.line_to(self.history.at()));
        }
    }

    #[test]
    fn every_step_of_a_line_is_undone_and_done_again() {
        let mut m = Model::new();
        for _ in 0..50 {
            m.record();
        }
        assert_eq!(m.history.at(), 50);
        for left in (0..50).rev() {
            assert!(m.undo());
            assert_eq!(m.history.at(), left);
            m.check();
        }
        assert!(!m.undo(), "nothing is left to undo at the start");
        for now in 1..=50 {
            assert!(m.redo());
            assert_eq!(m.history.at(), now);
            m.check();
        }
        assert!(!m.redo());
    }

    #[test]
    fn a_change_after_an_undo_starts_a_branch_and_keeps_the_old_one() {
        let mut m = Model::new();
        let (a, b, c) = (m.record(), m.record(), m.record());
        assert!(m.undo() && m.undo());
        assert_eq!(m.history.at(), a);
        // Something new: a branch beside b.
        let d = m.record();
        assert_eq!(m.history.steps()[a].children, [b, d]);
        assert!(m.history.steps()[b].is_undone() && m.history.steps()[c].is_undone());
        assert!(!m.redo(), "the new branch has nothing to do again");
        // Undo and redo stay on the branch that was used last.
        assert!(m.undo());
        assert!(m.redo());
        assert_eq!(m.history.at(), d);
        // The old branch is still there to go to.
        assert_eq!(m.go(c), Next::There);
        assert_eq!(m.done, BTreeSet::from([a, b, c]));
        // And from there, redo after undo comes back to it, not to d.
        assert!(m.undo() && m.undo());
        assert_eq!(m.history.at(), a);
        assert!(m.redo());
        assert_eq!(m.history.at(), b);
    }

    #[test]
    fn earlier_and_later_go_through_every_step_of_every_branch() {
        let mut m = Model::new();
        let (_a, b, _c) = (m.record(), m.record(), m.record());
        m.go(b);
        m.record();
        m.go(0);
        m.record();
        let all = m.history.steps().len();
        m.go(0);
        let mut seen = vec![0];
        while let Some(next) = m.history.later() {
            assert_eq!(m.go(next), Next::There);
            m.check();
            seen.push(m.history.at());
        }
        assert_eq!(seen, (0..all).collect::<Vec<_>>());
        while let Some(before) = m.history.earlier() {
            assert_eq!(m.go(before), Next::There);
            m.check();
        }
        assert_eq!(m.history.at(), 0);
    }

    #[test]
    fn any_step_is_reached_from_any_other_in_a_tree_made_at_random() {
        // The same numbers each time.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut random = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let mut m = Model::new();
        for _ in 0..400 {
            match random(4) {
                0 => {
                    let to = random(m.history.steps().len());
                    assert_eq!(m.go(to), Next::There);
                    assert_eq!(m.history.at(), to);
                }
                1 => {
                    m.undo();
                }
                2 => {
                    m.redo();
                }
                _ => {
                    m.record();
                }
            }
            m.check();
        }
    }

    #[test]
    fn a_step_that_cannot_be_undone_is_gone_past() {
        let mut h = History::new();
        let a = h.record("a".into(), Some(job(1, false)));
        let gone = h.record("Delete old.iso".into(), None);
        assert!(h.steps()[gone].is_final());
        // Undo takes back the change before it.
        assert_eq!(h.to_undo(), Some(a));
        let Next::Run(m) = h.toward(0) else {
            panic!("a job to run");
        };
        assert_eq!((m.step, m.way), (a, Way::Undo));
        h.finished(a, Way::Undo, true, Some(job(1, true)));
        assert_eq!(h.at(), 0);
        assert_eq!(h.toward(0), Next::There);
        // Redo does it again, and going on from there passes the step
        // that was never undone.
        assert_eq!(h.to_redo(), Some(a));
        let Next::Run(m) = h.toward(gone) else {
            panic!("a job to run");
        };
        assert_eq!((m.step, m.way), (a, Way::Redo));
        h.finished(a, Way::Redo, true, Some(job(1, false)));
        assert_eq!(h.toward(gone), Next::There);
        assert_eq!(h.at(), gone);
        assert_eq!(h.to_redo(), None);
    }

    #[test]
    fn a_job_that_did_nothing_leaves_the_step_where_it_was() {
        let mut h = History::new();
        let a = h.record("a".into(), Some(job(1, false)));
        assert!(matches!(h.toward(0), Next::Run(_)));
        h.finished(a, Way::Undo, false, None);
        assert_eq!(h.at(), a);
        assert_eq!(h.to_undo(), Some(a));
    }

    #[test]
    fn an_undone_step_with_nothing_to_do_it_again_is_in_the_way() {
        let mut h = History::new();
        let a = h.record("a".into(), Some(job(1, false)));
        let b = h.record("b".into(), Some(job(2, false)));
        assert!(matches!(h.toward(a), Next::Run(_)));
        // The job that took b back says nothing takes that back.
        h.finished(b, Way::Undo, true, None);
        assert_eq!(h.at(), a);
        assert!(h.steps()[b].is_lost());
        assert_eq!(h.to_redo(), Some(b));
        assert_eq!(h.toward(b), Next::Stuck(b));
        assert_eq!(h.at(), a);
    }

    #[test]
    fn kept_files_are_let_go_of_until_they_fit_the_undone_and_the_oldest_first() {
        use crate::ops::{Clash, Outcome, Progress, run};
        use std::fs;
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir(at.join("to")).unwrap();
        let done = |job: &Job| -> Outcome { run(job, &Progress::default()) };
        // Three copies that each replace a file of 100 bytes.
        let mut h = History::new();
        let mut steps = Vec::new();
        for name in ["a", "b", "c"] {
            fs::write(at.join(name), "new").unwrap();
            fs::write(at.join("to").join(name), "o".repeat(100)).unwrap();
            let out = done(&Job::Copy {
                from: vec![at.join(name)],
                to: at.join("to"),
                how: Clash::Replace.into(),
            });
            steps.push(h.record(name.to_owned(), out.undo));
        }
        let (a, b, c) = (steps[0], steps[1], steps[2]);
        // The last one is undone: its copy is kept now, to do it again.
        let Next::Run(m) = h.toward(b) else {
            panic!("a job to run");
        };
        let out = done(&m.job);
        h.finished(c, Way::Undo, out.done > 0, out.undo);
        fs::write(at.join("to/c"), "o".repeat(100)).unwrap();
        // What these three keep, as the disk would be asked. The tests
        // beside this one keep files in the same folder.
        let mine: Vec<PathBuf> = steps.iter().flat_map(|id| h.steps()[*id].held()).collect();
        assert_eq!(mine.len(), 3);
        let all = kept::usage();
        let folder = all.iter().find(|u| u.slots.contains_key(&mine[0])).unwrap();
        let slots: HashMap<PathBuf, u64> = (mine.iter())
            .map(|slot| (slot.clone(), folder.slots[slot]))
            .collect();
        let usage = kept::Usage {
            bytes: slots.values().sum(),
            slots,
            free: Some(0),
            ..folder.clone()
        };
        assert_eq!(usage.bytes, 100 + 100 + 3);
        // No limit, or one that is not reached: nothing goes.
        let none = kept::Limits {
            gigabytes: None,
            percent: None,
        };
        assert_eq!(
            h.make_room(std::slice::from_ref(&usage), &none),
            (vec![], 0)
        );
        let roomy = kept::Usage {
            free: Some(1 << 40),
            ..usage.clone()
        };
        assert_eq!(h.make_room(&[roomy], &kept::Limits::default()).1, 0);
        // Room for half of it: the undone step goes first, then the
        // oldest that is done. The newest that is done stays.
        let half = kept::Limits {
            gigabytes: None,
            percent: Some(50),
        };
        let (free, gave_up) = h.make_room(std::slice::from_ref(&usage), &half);
        assert_eq!(gave_up, 2);
        assert_eq!(free, [mine[2].clone(), mine[0].clone()]);
        assert!(h.steps()[c].is_lost() && h.steps()[c].is_freed());
        assert!(h.steps()[a].is_final() && h.steps()[a].is_freed());
        assert!(!h.steps()[b].is_freed());
        kept::free(&free);
        assert!(!mine[0].exists() && !mine[2].exists());
        // The one that stayed is still undone as before.
        assert_eq!(h.to_undo(), Some(b));
        let Next::Run(m) = h.toward(a) else {
            panic!("a job to run");
        };
        assert!(done(&m.job).is_clean());
        assert_eq!(
            fs::read_to_string(at.join("to/b")).unwrap(),
            "o".repeat(100)
        );
    }

    #[test]
    fn the_tree_is_laid_out_in_lanes_the_newest_step_first() {
        let mut m = Model::new();
        // 1 - 2 - 3, then from 1: 4 - 5, then from the start: 6.
        let (a, _b, c) = (m.record(), m.record(), m.record());
        m.go(a);
        let (_d, e) = (m.record(), m.record());
        m.go(0);
        let f = m.record();
        let rows = m.history.rows();
        assert_eq!(
            rows.iter().map(|row| row.step).collect::<Vec<_>>(),
            [6, 5, 4, 3, 2, 1, 0]
        );
        let row = |step: usize| rows.iter().find(|row| row.step == step).unwrap();
        // The newest branch is leftmost; the others run beside it.
        assert_eq!((row(f).lane, row(f).above, row(f).below), (0, false, true));
        assert_eq!((row(e).lane, row(e).above), (1, false));
        assert_eq!(row(e).through, [0]);
        assert_eq!((row(c).lane, row(c).through.clone()), (2, vec![0, 1]));
        // Where two branches started from one step, one line ends there.
        assert_eq!((row(a).lane, row(a).joins.clone()), (1, vec![2]));
        assert_eq!(row(a).through, [0]);
        // All end at the start.
        let start = row(0);
        assert_eq!((start.lane, start.above, start.below), (0, true, false));
        assert_eq!(start.joins, [1]);
        assert!(start.through.is_empty());
    }

    #[test]
    fn the_way_to_a_step_is_counted_before_it_is_gone() {
        let mut m = Model::new();
        let (a, _b, c) = (m.record(), m.record(), m.record());
        m.go(a);
        let (_d, e) = (m.record(), m.record());
        assert_eq!(m.history.way_to(e), (0, 0));
        assert_eq!(m.history.way_to(a), (2, 0));
        assert_eq!(m.history.way_to(c), (2, 2));
        assert_eq!(m.history.way_to(0), (3, 0));
        // A step that cannot be undone is not counted: it is gone past.
        let gone = m.history.record("Delete".into(), None);
        assert_eq!(m.history.way_to(a), (2, 0));
        assert_eq!(m.history.way_to(gone), (0, 0));
    }

    #[test]
    fn old_steps_are_forgotten_and_what_was_made_after_them_stays() {
        use std::time::Duration;
        let mut m = Model::new();
        let (a, _b, _c) = (m.record(), m.record(), m.record());
        m.go(a);
        let (_d, e) = (m.record(), m.record());
        // One made each second, and the first two are too old.
        let start = SystemTime::UNIX_EPOCH;
        for (id, step) in m.history.steps.iter_mut().enumerate() {
            step.when = start + Duration::from_secs(id as u64);
        }
        assert!(m.history.forget(start).is_empty());
        assert_eq!(m.history.steps().len(), 6);
        m.history.forget(start + Duration::from_millis(2500));
        // The third was undone and what it was made after is gone: it
        // goes too. The line the files are on starts from the start.
        let titles: Vec<&str> = (m.history.steps().iter())
            .map(|step| step.title.as_str())
            .collect();
        assert_eq!(titles, ["Start", "step 4", "step 5"]);
        assert!(m.history.is_sound());
        assert_eq!(m.history.at(), 2);
        assert_eq!(m.history.steps()[1].parent, Some(0));
        assert_eq!(m.history.steps()[0].children, [1]);
        assert_eq!(m.history.way_to(0), (2, 0));
        assert_eq!(e, 5);
        // All of them are forgotten in the end, and the start stays.
        m.history.forget(start + Duration::from_secs(60));
        assert_eq!(m.history.steps().len(), 1);
        assert_eq!(m.history.at(), 0);
        assert!(m.history.is_sound());
    }

    #[test]
    fn a_history_is_written_and_read_again_as_it_was() {
        let mut m = Model::new();
        let (a, _b) = (m.record(), m.record());
        m.go(a);
        m.record();
        let text = serde_json::to_string(&m.history).unwrap();
        let mut read: History = serde_json::from_str(&text).unwrap();
        assert!(read.is_sound());
        assert_eq!(read.at(), m.history.at());
        assert_eq!(read.rows(), m.history.rows());
        assert_eq!(read.way_to(2), m.history.way_to(2));
        // One that leads nowhere is not taken for a tree.
        read.at = 9;
        assert!(!read.is_sound());
        read.at = 0;
        read.steps[1].parent = Some(2);
        assert!(!read.is_sound());
    }

    #[test]
    fn a_change_made_while_a_step_is_undone_keeps_the_cursor() {
        let mut h = History::new();
        let a = h.record("a".into(), Some(job(1, false)));
        assert!(matches!(h.toward(0), Next::Run(_)));
        // Before the undo is over, something else was done.
        let b = h.record("b".into(), Some(job(2, false)));
        h.finished(a, Way::Undo, true, Some(job(1, true)));
        assert_eq!(h.at(), b);
        // Undo then takes b back, and goes past a, which is undone.
        assert_eq!(h.to_undo(), Some(b));
    }
}
