use std::io::{self, Write};

use cobalt_format::World;
use cobalt_protocol::registry::TileSection;
use cobalt_protocol::{HEADER_LEN, ProtocolError, Remainder, S2c, Writer};
use flate2::Compression;
use flate2::write::DeflateEncoder;
use tracing::warn;

use super::Region;
use crate::engine::ClientError;

pub(super) fn packets(
    world: &World,
    region: &Region,
    scratch: &mut Vec<u8>,
    fast: bool,
) -> Result<Vec<Box<[u8]>>, ClientError> {
    let mut packets = Vec::new();
    encode(world, region, scratch, fast, &mut packets)?;
    Ok(packets)
}

fn encode(
    world: &World,
    region: &Region,
    scratch: &mut Vec<u8>,
    fast: bool,
    out: &mut Vec<Box<[u8]>>,
) -> Result<(), ClientError> {
    match packet(world, region, scratch, fast, true) {
        Ok(packet) => {
            out.push(packet);
            Ok(())
        }
        Err(ClientError::Protocol(ProtocolError::PacketTooLarge(_))) => {
            if region.columns.len() == 1 && region.rows.len() == 1 {
                warn!(
                    x = region.columns.start,
                    y = region.rows.start,
                    "dropping oversized tile label"
                );
                out.push(packet(world, region, scratch, fast, false)?);
                Ok(())
            } else {
                let (first, second) = split(region);
                encode(world, &first, scratch, fast, out)?;
                encode(world, &second, scratch, fast, out)
            }
        }
        Err(error) => Err(error),
    }
}

fn split(region: &Region) -> (Region, Region) {
    if region.rows.len() > 1 {
        let middle = region.rows.start + region.rows.len() / 2;
        (
            Region { columns: region.columns.clone(), rows: region.rows.start..middle },
            Region { columns: region.columns.clone(), rows: middle..region.rows.end },
        )
    } else {
        let middle = region.columns.start + region.columns.len() / 2;
        (
            Region { columns: region.columns.start..middle, rows: region.rows.clone() },
            Region { columns: middle..region.columns.end, rows: region.rows.clone() },
        )
    }
}

fn packet(
    world: &World,
    region: &Region,
    scratch: &mut Vec<u8>,
    fast: bool,
    labels: bool,
) -> Result<Box<[u8]>, ClientError> {
    scratch.clear();
    write_stream(world, region, scratch, labels)?;
    let payload = deflate(scratch, fast)?;

    let mut packet = Vec::with_capacity(HEADER_LEN + payload.len());
    S2c::from(TileSection { payload: Remainder(&payload) }).write(&mut packet)?;
    Ok(packet.into_boxed_slice())
}

fn deflate(stream: &[u8], fast: bool) -> io::Result<Vec<u8>> {
    let level = if fast { Compression::fast() } else { Compression::default() };
    let mut encoder = DeflateEncoder::new(Vec::with_capacity(stream.len() / 2), level);
    encoder.write_all(stream)?;
    encoder.finish()
}

fn write_stream(
    world: &World,
    region: &Region,
    out: &mut Vec<u8>,
    labels: bool,
) -> Result<(), ClientError> {
    let start_x: i32 = checked_usize(region.columns.start)?;
    let start_y: i32 = checked_usize(region.rows.start)?;
    let width: i16 = checked_usize(region.columns.len())?;
    let height: i16 = checked_usize(region.rows.len())?;
    out.extend_from_slice(&start_x.to_le_bytes());
    out.extend_from_slice(&start_y.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());

    world.tiles.write_region(
        region.columns.clone(),
        region.rows.clone(),
        &world.frame_important,
        out,
    );
    if labels {
        write_labelled(
            out,
            region,
            world.chests.iter().map(|chest| (chest.x, chest.y, chest.name.as_str())),
        )?;
        write_labelled(
            out,
            region,
            world.signs.iter().map(|sign| (sign.x, sign.y, sign.text.as_str())),
        )?;
    } else {
        out.extend_from_slice(&0i16.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
    }
    out.extend_from_slice(&0i16.to_le_bytes());
    Ok(())
}

fn write_labelled<'a>(
    out: &mut Vec<u8>,
    region: &Region,
    entries: impl Iterator<Item = (i32, i32, &'a str)>,
) -> Result<(), ClientError> {
    let entries: Vec<_> =
        entries.enumerate().filter(|(_, (x, y, _))| region.contains(*x, *y)).collect();

    let count: i16 = checked_usize(entries.len())?;
    out.extend_from_slice(&count.to_le_bytes());
    for (id, (x, y, label)) in entries {
        let id: i16 = checked_usize(id)?;
        let x: i16 = checked_i32(x)?;
        let y: i16 = checked_i32(y)?;
        for value in [id, x, y] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        Writer::new(out).string(label)?;
    }
    Ok(())
}

fn checked_usize<T: TryFrom<usize>>(value: usize) -> Result<T, ClientError> {
    T::try_from(value).map_err(|_| ClientError::OutOfRange(i64::try_from(value).unwrap_or(i64::MAX)))
}

fn checked_i32<T: TryFrom<i32>>(value: i32) -> Result<T, ClientError> {
    T::try_from(value).map_err(|_| ClientError::OutOfRange(i64::from(value)))
}
