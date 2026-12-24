//! A server handles what clients send and sends what servers send. The first
//! two calls do that and must stay out of the expected errors.

use packets::agent::ingame::{ExchangeInviteRequest, ExchangeInviteResponse};
use packets::{C2s, S2c};

fn handle<P: C2s>() {}

fn send<P: S2c>(_packet: P) {}

fn main() {
    handle::<ExchangeInviteRequest>();
    send(ExchangeInviteResponse::Accepted { unique_id: 7 });

    handle::<ExchangeInviteResponse>();
    send(ExchangeInviteRequest { unique_id: 7 });
}
