//! Which side sends a packet, as a type: [`C2s`] for what a client sends,
//! [`S2c`] for what a server sends.
//!
//! Idea: a row of the `packets!` table may carry columns, and such a row
//! implements the trait for its type. A function over `P: C2s` then refuses a
//! server's packet at compile time. The other columns become constants of the
//! trait. They are meant for the transport, the rate budget and the state
//! filter, so that none of them has to keep a list of opcodes of its own. Who
//! has an opcode and no type yet asks [`crate::rate`].
//!
//! A row without columns stays valid, but its type has no direction and
//! implements neither trait. The ratchet `opcode_ohne_richtung` counts these
//! rows down to zero.

/// A packet a client sends. A column the row leaves out has the default below.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not marked as sent by a client",
    label = "its row in `packets!` says neither `c2s` nor `both`"
)]
pub trait C2s {
    const OP: u16;
    const SERVICE: Service = Service::Agent;
    /// Whether it travels as a `0x600D` multi-part, whatever its size.
    const MASSIVE: bool = false;
    const RATE: Rate;
    const FILTER: Filter = Filter::Checked;
}

/// A packet a server sends. It has no rate and no filter: both guard the
/// server against what a client sends.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not marked as sent by a server",
    label = "its row in `packets!` says neither `s2c` nor `both`"
)]
pub trait S2c {
    const OP: u16;
    const SERVICE: Service = Service::Agent;
    /// Whether it travels as a `0x600D` multi-part, whatever its size.
    const MASSIVE: bool = false;
}

/// One sub-kind of a request that several features share, such as the buy (8)
/// of 0x7034. The first byte of the request says which it is, and this type is
/// the rest of the body.
pub trait SubKind {
    type Whole: C2s;
    const KIND: u8;
}

/// The server role a packet belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Gateway,
    Agent,
    /// Both roles: the traffic of the connection itself.
    All,
}

/// What a client's packet counts as in the rate budget of its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rate {
    /// Moves or turns the character or its pet. In our captures the original
    /// client reports a turn (0x7024) up to 28 times a second.
    Movement,
    /// Everything the other three do not name, also what the client sends
    /// unasked: its settings in a burst after loading (0x7158), a guide flag
    /// again and again until it is answered (0x70EA).
    Action,
    Chat,
    /// What no player does in quick succession: the traffic of the connection
    /// itself, login, loading and logout, and the management of friends, guild,
    /// academy, mail and storage.
    Rare,
}

/// Whether a client's packet passes the state filter before its handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Checked,
    /// Never filtered: the name exchange and the heartbeat (0x2001, 0x2002).
    Free,
}

/// Whether the opcode's first digit alone says that a client sends it. The
/// digit is a convention: a capture, or what the original client builds or
/// reads, wins over it (docs/protocol/opcodes.md).
pub(crate) const fn c2s_range(opcode: u16) -> bool {
    matches!(opcode >> 12, 0x2 | 0x6 | 0x7)
}

/// The same for what a server sends.
pub(crate) const fn s2c_range(opcode: u16) -> bool {
    matches!(opcode >> 12, 0x3 | 0xA | 0xB)
}

/// Implements the traits for one row with columns:
///
/// ```text
/// 0x7025 => ChatRequest { c2s, rate: Chat }
/// 0xA100 => PatchResponse { s2c, service: Gateway, massive: true }
/// 0x2001 => ModuleIdentification {
///     both, evidence: "captured: 176 c2s, 243 s2c", service: All, rate: Rare, filter: Free
/// }
/// ```
///
/// The direction comes first: `c2s`, `s2c`, or `both` for one body that
/// travels both ways. The others follow in the order `evidence`, `service`,
/// `massive`, `rate`, `filter`, each only where it differs from the trait's
/// default. Two have no default, and a row that lacks one does not compile:
/// `rate` on every packet a client sends, and `evidence`, a capture or what the
/// original client builds or reads, where the opcode's range does not say the
/// direction.
macro_rules! identity {
    ($opcode:literal => $name:ident {
        c2s
        $(, evidence: $evidence:literal)?
        $(, service: $service:ident)?
        $(, massive: $massive:literal)?
        , rate: $rate:ident
        $(, filter: $filter:ident)?
        $(,)?
    }) => {
        // Keeps the other packets of the table out of the compiler's error.
        #[diagnostic::do_not_recommend]
        impl $crate::identity::C2s for $name {
            const OP: u16 = $opcode;
            $(const SERVICE: $crate::identity::Service = $crate::identity::Service::$service;)?
            $(const MASSIVE: bool = $massive;)?
            const RATE: $crate::identity::Rate = $crate::identity::Rate::$rate;
            $(const FILTER: $crate::identity::Filter = $crate::identity::Filter::$filter;)?
        }
        const _: () = assert!(
            $crate::identity::c2s_range($opcode) || !concat!($($evidence)?).is_empty(),
            concat!(
                stringify!($opcode), " ", stringify!($name),
                ": its range does not say c2s, so the row needs `evidence: \"...\"`"
            )
        );
    };
    ($opcode:literal => $name:ident {
        s2c
        $(, evidence: $evidence:literal)?
        $(, service: $service:ident)?
        $(, massive: $massive:literal)?
        $(,)?
    }) => {
        #[diagnostic::do_not_recommend]
        impl $crate::identity::S2c for $name {
            const OP: u16 = $opcode;
            $(const SERVICE: $crate::identity::Service = $crate::identity::Service::$service;)?
            $(const MASSIVE: bool = $massive;)?
        }
        const _: () = assert!(
            $crate::identity::s2c_range($opcode) || !concat!($($evidence)?).is_empty(),
            concat!(
                stringify!($opcode), " ", stringify!($name),
                ": its range does not say s2c, so the row needs `evidence: \"...\"`"
            )
        );
    };
    ($opcode:literal => $name:ident {
        both
        , evidence: $evidence:literal
        $(, service: $service:ident)?
        $(, massive: $massive:literal)?
        , rate: $rate:ident
        $(, filter: $filter:ident)?
        $(,)?
    }) => {
        identity! { $opcode => $name {
            c2s
            , evidence: $evidence
            $(, service: $service)?
            $(, massive: $massive)?
            , rate: $rate
            $(, filter: $filter)?
        } }
        identity! { $opcode => $name {
            s2c
            , evidence: $evidence
            $(, service: $service)?
            $(, massive: $massive)?
        } }
    };
    ($opcode:literal => $name:ident { $($columns:tt)* }) => {
        compile_error!(concat!(
            stringify!($opcode), " ", stringify!($name),
            ": cannot read these columns. Their order is direction, evidence, service, ",
            "massive, rate, filter. `c2s` needs a `rate`, `both` needs `evidence` and a ",
            "`rate`, `s2c` has neither `rate` nor `filter`."
        ));
    };
}

/// The rate class of a row's columns as an `Option`. A row that only a server
/// sends has none.
macro_rules! rate {
    (
        $direction:ident
        $(, evidence: $evidence:literal)?
        $(, service: $service:ident)?
        $(, massive: $massive:literal)?
        , rate: $rate:ident
        $($columns:tt)*
    ) => {
        Some($crate::identity::Rate::$rate)
    };
    ($($columns:tt)*) => {
        None
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    enum Ask {}
    enum Answer {}
    enum Either {}

    identity! { 0x7001 => Ask { c2s, rate: Chat } }
    identity! { 0xB001 => Answer { s2c, service: Gateway, massive: true } }
    identity! { 0x4001 => Either {
        both,
        evidence: "a test row",
        service: All,
        massive: true,
        rate: Rare,
        filter: Free,
    } }

    fn c2s<P: C2s>() -> (u16, Service, bool, Rate, Filter) {
        (P::OP, P::SERVICE, P::MASSIVE, P::RATE, P::FILTER)
    }

    fn s2c<P: S2c>() -> (u16, Service, bool) {
        (P::OP, P::SERVICE, P::MASSIVE)
    }

    /// What a row names reaches its type, what it leaves out is the default,
    /// and a `both` row gives its columns to both directions.
    #[test]
    fn a_rows_columns_are_constants_of_its_type() {
        assert_eq!(
            c2s::<Ask>(),
            (0x7001, Service::Agent, false, Rate::Chat, Filter::Checked)
        );
        assert_eq!(s2c::<Answer>(), (0xB001, Service::Gateway, true));
        assert_eq!(
            c2s::<Either>(),
            (0x4001, Service::All, true, Rate::Rare, Filter::Free)
        );
        assert_eq!(s2c::<Either>(), (0x4001, Service::All, true));
    }

    /// The table gives a client's opcode its class: in a row for one direction,
    /// for both, and for the client's half of an opcode with two bodies.
    #[test]
    fn a_clients_opcode_has_a_rate_and_a_servers_has_none() {
        assert_eq!(crate::rate(0x7025), Some(Rate::Chat));
        assert_eq!(crate::rate(0x2001), Some(Rate::Rare));
        assert_eq!(crate::rate(0x3091), Some(Rate::Action));
        assert_eq!(crate::rate(0xB007), None);
        assert_eq!(crate::rate(0x6005), None);
        assert_eq!(crate::rate(0xFFFF), None);
    }

    /// A row has to give `evidence` where the range names the wrong side
    /// (0x3012 is a client's, 0x6005 a server's) or none (0x4000).
    #[test]
    fn the_range_does_not_say_every_direction() {
        assert!(c2s_range(0x7001) && s2c_range(0xB001));
        assert!(!c2s_range(0x3012) && !s2c_range(0x6005));
        assert!(!c2s_range(0x4000) && !s2c_range(0x4000));
    }
}
