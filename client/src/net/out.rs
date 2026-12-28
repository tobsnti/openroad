//! The client's one way to send: [`NetOut::send`].
//!
//! Idea: a packet's row in `packets!` already says that a client sends it, on
//! which opcode and to which server. So a system hands over the packet and
//! nothing else, and a packet that only a server sends does not compile. What
//! it hands over waits in the connection's queue until `send_packets` writes it
//! in `PostUpdate`; the answer lock and the encryption are applied there, to
//! every frame alike.

use bevy::ecs::system::SystemParam;
use bevy::log::info;
use bevy::prelude::{Query, With};
use bytes::Bytes;
use packets::identity::Service;
use packets::C2s;

use super::connection::{AgentConnection, GatewayConnection, SilkroadConnection};

/// Sends packets from a system or an observer.
#[derive(SystemParam)]
pub struct NetOut<'w, 's> {
    gateway: Query<'w, 's, &'static SilkroadConnection, With<GatewayConnection>>,
    agent: Query<'w, 's, &'static SilkroadConnection, With<AgentConnection>>,
}

impl NetOut<'_, '_> {
    /// Queues `packet` for the server its row names. Without a connection to
    /// that server the packet is dropped, so that it cannot fire in a later
    /// session, and the answer is `false`.
    pub fn send<P: C2s + Into<Bytes>>(&self, packet: P) -> bool {
        const { assert!(!P::MASSIVE, "the frame codec writes no 0x600D parts") };
        self.queue(P::SERVICE, P::OP, packet.into())
    }

    /// Queues a frame built by hand for the agent server. It is for the two
    /// probes, `NETCHECK_PROBE` and `openroad/packet_send`: their opcode is
    /// known only at run time and may have no type at all.
    pub fn send_raw(&self, opcode: u16, body: Bytes) -> bool {
        self.queue(Service::Agent, opcode, body)
    }

    /// Whether `service` is connected, for a system that does something else
    /// offline.
    pub fn connected(&self, service: Service) -> bool {
        self.connections(service).next().is_some()
    }

    fn queue(&self, service: Service, opcode: u16, body: Bytes) -> bool {
        let mut queued = false;
        for connection in self.connections(service) {
            connection.queue(opcode, body.clone());
            queued = true;
        }
        // A keep-alive goes to whatever is open, and that may be nothing.
        if !queued && service != Service::All {
            info!("network: no {service:?} connection, {opcode:#06X} not sent");
        }
        queued
    }

    fn connections(&self, service: Service) -> impl Iterator<Item = &SilkroadConnection> {
        let gateway = self.gateway.single().ok();
        let agent = self.agent.single().ok();
        match service {
            Service::Gateway => [gateway, None],
            Service::Agent => [agent, None],
            Service::All => [gateway, agent],
        }
        .into_iter()
        .flatten()
    }
}

#[cfg(test)]
pub(crate) use tests::{queued, sent_by};

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::{IntoSystem, World};
    use packets::agent::ingame::SelectEntityRequest;
    use packets::gateway::ShardListRequest;
    use packets::global::KeepAlive;

    use super::*;

    /// What `system` sends with the agent server connected: opcode and body of
    /// every frame, in order.
    pub(crate) fn sent_by<M>(system: impl IntoSystem<(), (), M>) -> Vec<(u16, Vec<u8>)> {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        world.spawn((connection, AgentConnection));
        world.run_system_once(system).expect("the system runs");
        queued::<AgentConnection>(&mut world)
    }

    /// Opcode and body of every frame that waits to go to the server `Marker` stands for.
    pub(crate) fn queued<Marker: bevy::prelude::Component>(
        world: &mut World,
    ) -> Vec<(u16, Vec<u8>)> {
        world
            .query_filtered::<&SilkroadConnection, With<Marker>>()
            .single(world)
            .expect("the connection")
            .queued()
    }

    /// The packet's row names the server; a keep-alive goes to both.
    #[test]
    fn a_packet_goes_to_the_server_its_row_names() {
        let (gateway, _gateway_peer) = SilkroadConnection::loopback();
        let (agent, _agent_peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        world.spawn((gateway, GatewayConnection));
        world.spawn((agent, AgentConnection));

        world
            .run_system_once(|out: NetOut| {
                assert!(out.send(ShardListRequest));
                assert!(out.send(SelectEntityRequest { unique_id: 7 }));
                assert!(out.send(KeepAlive));
            })
            .expect("the system runs");

        assert_eq!(
            queued::<GatewayConnection>(&mut world),
            [(0x6101, vec![]), (0x2002, vec![])]
        );
        assert_eq!(
            queued::<AgentConnection>(&mut world),
            [(0x7045, vec![7, 0, 0, 0]), (0x2002, vec![])]
        );
    }

    /// Without its server a packet is dropped, also when the other server is
    /// connected.
    #[test]
    fn a_packet_without_its_server_is_dropped() {
        let (gateway, _peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        world.spawn((gateway, GatewayConnection));

        world
            .run_system_once(|out: NetOut| {
                assert!(!out.connected(Service::Agent));
                assert!(!out.send(SelectEntityRequest { unique_id: 7 }));
            })
            .expect("the system runs");

        assert!(queued::<GatewayConnection>(&mut world).is_empty());
    }
}
