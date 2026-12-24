use bevy::prelude::{info, warn, Commands, MessageReader, Resource};

use packets::gateway::{ShardListPingResponse, ShardListRequest, ShardListResponse};

use crate::net::out::NetOut;

#[derive(Resource)]
pub struct ShardList(pub ShardListResponse);

pub(crate) fn on_shardlist_ping_response(
    mut events: MessageReader<ShardListPingResponse>,
    out: NetOut,
) {
    match events.read().next() {
        None => return,
        Some(res) => {
            // The packet is a counted list, so an empty one is legal (and what
            // a gateway with no farm configured sends) — not an error arm.
            if res.farms.is_empty() {
                warn!("[ShardListPingResponse]: the gateway advertised no farms");
            }
            for farm in &res.farms {
                info!(
                    "[ShardListPingResponse]: farm_id = {}, ip = {}",
                    farm.id, farm.ip
                );
            }

            out.send(ShardListRequest {});
        }
    }
}

pub(crate) fn on_shardlist_response(
    mut events: MessageReader<ShardListResponse>,
    mut commands: Commands,
) {
    if let Some(res) = events.read().next() {
        info!(
            "[ShardListResponse]: farms = {:?}, shards = {:?}",
            res.farms, res.shards
        );
        commands.insert_resource(ShardList(res.clone()));
    }
}
