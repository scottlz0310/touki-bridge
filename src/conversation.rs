//! 相談の進み具合。発言の並びと、相手とのつながりの寿命を持つ。

use crate::chat::{Event, Session};
use crate::error::Result;

/// 相談を始める準備がどこまでできているか。先に片付けるべきものから並べる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    /// 会話の相手になる Claude Code が無い。
    NoClaude,
    /// 入力内容が Claude へ送られることに同意していない。
    NoConsent,
    /// 様式を読むための申請用総合ソフトが無い。
    NoSoftware,
    Ready,
}

impl Readiness {
    pub fn of(claude: bool, consent: bool, software: bool) -> Self {
        match (claude, consent, software) {
            (false, _, _) => Self::NoClaude,
            (_, false, _) => Self::NoConsent,
            (_, _, false) => Self::NoSoftware,
            _ => Self::Ready,
        }
    }
}

/// 相談の相手。
pub trait Partner {
    fn send(&mut self, text: &str) -> Result<()>;
    /// 届いている出来事を 1 つ取り出す。待たない。
    fn next_event(&mut self) -> Option<Event>;
}

impl Partner for Session {
    fn send(&mut self, text: &str) -> Result<()> {
        Session::send(self, text)
    }

    fn next_event(&mut self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    User(String),
    Assistant(String),
    Problem(String),
}

pub struct Conversation<P> {
    /// 書きかけの文。
    pub input: String,
    entries: Vec<Entry>,
    partner: Option<P>,
    working: Option<&'static str>,
}

impl<P> Default for Conversation<P> {
    fn default() -> Self {
        Self {
            input: String::new(),
            entries: Vec::new(),
            partner: None,
            working: None,
        }
    }
}

impl<P: Partner> Conversation<P> {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// 返事を待っている間の説明。待っていなければ `None`。
    pub fn working(&self) -> Option<&'static str> {
        self.working
    }

    pub fn can_submit(&self) -> bool {
        self.working.is_none() && !self.input.trim().is_empty()
    }

    /// 書きかけの文を送る。相手がいなければ `start` でつなぐ。送れなければ文は残す。
    pub fn submit(&mut self, start: impl FnOnce() -> Result<P>) {
        if !self.can_submit() {
            return;
        }
        let text = self.input.trim().to_owned();
        if let Err(error) = self.send(&text, start) {
            self.partner = None;
            self.report(error.to_string());
            return;
        }
        self.input.clear();
        self.entries.push(Entry::User(text));
        self.working = Some("考えています");
    }

    fn send(&mut self, text: &str, start: impl FnOnce() -> Result<P>) -> Result<()> {
        let partner = match &mut self.partner {
            Some(partner) => partner,
            none => none.insert(start()?),
        };
        partner.send(text)
    }

    /// 届いた出来事を反映する。返事が終わったか、失敗したら true を返す。
    pub fn receive(&mut self) -> bool {
        let mut finished = false;
        while let Some(event) = self.partner.as_mut().and_then(P::next_event) {
            match event {
                Event::Text(text) => self.entries.push(Entry::Assistant(text)),
                Event::Working(label) => self.working = Some(label),
                Event::TurnDone => {
                    self.working = None;
                    finished = true;
                }
                Event::Failed(reason) => {
                    self.report(reason);
                    self.working = None;
                    self.partner = None;
                    finished = true;
                }
            }
        }
        finished
    }

    pub fn stop(&mut self) {
        self.partner = None;
        self.working = None;
        self.report(
            "止めました。次に送ると、ここまでの会話を覚えていない状態で始まります。".to_owned(),
        );
    }

    /// 書きかけの文は残し、発言とつながりを捨てる。
    pub fn restart(&mut self) {
        self.entries.clear();
        self.partner = None;
        self.working = None;
    }

    pub fn report(&mut self, problem: String) {
        self.entries.push(Entry::Problem(problem));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use super::*;
    use crate::error::Error;

    /// 送られた文を記録し、決めた出来事を返す相手。
    #[derive(Clone, Default)]
    struct Fake {
        sent: Rc<RefCell<Vec<String>>>,
        events: Rc<RefCell<VecDeque<Event>>>,
        broken: bool,
    }

    impl Partner for Fake {
        fn send(&mut self, text: &str) -> Result<()> {
            if self.broken {
                return Err(Error::msg("送れません"));
            }
            self.sent.borrow_mut().push(text.to_owned());
            Ok(())
        }

        fn next_event(&mut self) -> Option<Event> {
            self.events.borrow_mut().pop_front()
        }
    }

    impl Fake {
        fn will(&self, events: &[Event]) {
            self.events.borrow_mut().extend(events.iter().cloned());
        }

        /// 相手が捨てられたか。手元の 1 つだけが残っていれば true。
        fn dropped(&self) -> bool {
            Rc::strong_count(&self.sent) == 1
        }
    }

    #[test]
    fn 三つそろったときだけ相談を始められる() {
        use Readiness::*;
        for (claude, consent, software, expected) in [
            (true, true, true, Ready),
            (true, true, false, NoSoftware),
            (true, false, true, NoConsent),
            (true, false, false, NoConsent),
            (false, true, true, NoClaude),
            (false, false, false, NoClaude),
        ] {
            assert_eq!(Readiness::of(claude, consent, software), expected);
        }
    }

    fn talking(fake: &Fake) -> Conversation<Fake> {
        let mut talk = Conversation {
            input: " 相談です \n".to_owned(),
            ..Default::default()
        };
        talk.submit(|| Ok(fake.clone()));
        talk
    }

    fn no_start() -> Result<Fake> {
        panic!("つなぎ直してはいけない")
    }

    #[test]
    fn 送ると返事を待ち終わると次を同じ相手に送れる() {
        let fake = Fake::default();
        let mut talk = talking(&fake);
        assert_eq!(talk.entries(), [Entry::User("相談です".to_owned())]);
        assert_eq!(
            (talk.input.as_str(), talk.working()),
            ("", Some("考えています"))
        );

        fake.will(&[Event::Working("手続を探しています")]);
        assert!(!talk.receive());
        assert_eq!(talk.working(), Some("手続を探しています"));

        talk.input = "次".to_owned();
        assert!(!talk.can_submit(), "返事を待つ間は送れない");
        talk.submit(no_start);
        assert_eq!((talk.input.as_str(), fake.sent.borrow().len()), ("次", 1));

        fake.will(&[Event::Text("はい".to_owned()), Event::TurnDone]);
        assert!(talk.receive());
        assert_eq!(talk.entries()[1], Entry::Assistant("はい".to_owned()));
        assert_eq!(talk.working(), None);

        talk.submit(no_start);
        assert_eq!(*fake.sent.borrow(), ["相談です", "次"]);
    }

    #[test]
    fn 空の文は送らない() {
        for input in ["", " \n　"] {
            let mut talk = Conversation::<Fake> {
                input: input.to_owned(),
                ..Default::default()
            };
            assert!(!talk.can_submit());
            talk.submit(no_start);
            assert!(talk.entries().is_empty());
        }
    }

    #[test]
    fn 送れなければ文を残して次はつなぎ直す() {
        let broken = Fake {
            broken: true,
            ..Default::default()
        };
        for (start, reason) in [
            (Err(Error::msg("つなげません")), "つなげません"),
            (Ok(broken), "送れません"),
        ] {
            let mut talk = Conversation {
                input: "相談".to_owned(),
                ..Default::default()
            };
            talk.submit(|| start);
            assert_eq!(talk.entries(), [Entry::Problem(reason.to_owned())]);
            assert_eq!((talk.input.as_str(), talk.working()), ("相談", None));

            let fake = Fake::default();
            talk.submit(|| Ok(fake.clone()));
            assert_eq!(*fake.sent.borrow(), ["相談"]);
        }
    }

    #[test]
    fn 失敗したら相手を捨てて後の出来事は読まない() {
        let fake = Fake::default();
        let mut talk = talking(&fake);
        fake.will(&[
            Event::Failed("終了しました".to_owned()),
            Event::Text("後".to_owned()),
        ]);
        assert!(talk.receive());
        assert_eq!(
            talk.entries()[1..],
            [Entry::Problem("終了しました".to_owned())]
        );
        assert_eq!(talk.working(), None);
        assert!(fake.dropped());
        assert!(!talk.receive());
    }

    #[test]
    fn 止めると発言を残しやり直すと消す() {
        let fake = Fake::default();
        let mut talk = talking(&fake);
        talk.input = "書きかけ".to_owned();
        talk.stop();
        assert!(fake.dropped());
        assert_eq!((talk.entries().len(), talk.working()), (2, None));

        let fake = Fake::default();
        talk.submit(|| Ok(fake.clone()));
        talk.input = "書きかけ".to_owned();
        talk.restart();
        assert!(fake.dropped());
        assert_eq!((talk.entries().len(), talk.working()), (0, None));
        assert_eq!(talk.input, "書きかけ");
    }
}
