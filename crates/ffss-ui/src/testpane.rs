//! A pane for this crate's tests: three kinds, one of which holds a text.

use serde::{Deserialize, Serialize};

use crate::pane;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    List,
    Detail,
    Log,
}

impl pane::Kind for Kind {
    fn all() -> &'static [Kind] {
        &[Kind::List, Kind::Detail, Kind::Log]
    }

    fn label(self) -> &'static str {
        match self {
            Kind::List => "List",
            Kind::Detail => "Detail",
            Kind::Log => "Log",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Kind::List => "📋",
            Kind::Detail => "⊞",
            Kind::Log => "📜",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pane {
    List,
    Detail(Option<String>),
    Log,
}

impl pane::Pane for Pane {
    type Kind = Kind;

    fn new(kind: Kind) -> Self {
        match kind {
            Kind::List => Pane::List,
            Kind::Detail => Pane::Detail(None),
            Kind::Log => Pane::Log,
        }
    }

    fn kind(&self) -> Kind {
        match self {
            Pane::List => Kind::List,
            Pane::Detail(_) => Kind::Detail,
            Pane::Log => Kind::Log,
        }
    }

    fn default_title(&self) -> String {
        match self {
            Pane::Detail(Some(of)) => of.clone(),
            _ => pane::Kind::label(self.kind()).to_owned(),
        }
    }
}
