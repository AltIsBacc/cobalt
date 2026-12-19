use std::io::{self, Write};

use cobalt_format::World;
use cobalt_format::world::frame_important::FrameImportant;
use cobalt_format::world::tile::Tile;
use cobalt_protocol::registry::TileSection;
use cobalt_protocol::{HEADER_LEN, ProtocolError, Remainder, S2c, Writer};
use flate2::Compression;
use flate2::write::DeflateEncoder;
use tracing::warn;

use super::Region;
use crate::engine::ClientError;

pub(super) struct Job {
    region: Region,
    tiles: Vec<Tile>,
    frame_important: FrameImportant,
    chests: Vec<Label>,
    signs: Vec<Label>,
}

struct Label {
    id: usize,
    x: i32,
    y: i32,
    text: String,
}

impl Job {
    pub(super) fn new(world: &World, region: Region) -> Self {
        let size = world.header.size;
        let data = world.tiles.as_slice();
        let mut tiles = Vec::with_capacity(region.columns.len() * region.rows.len());
        for y in region.rows.clone() {
            let row = &data[y * size.width..][..size.width];
            tiles.extend_from_slice(&row[region.columns.clone()]);
        }
        let chests = collect(
            world
                .chests
                .iter()
                .enumerate()
                .map(|(id, chest)| (id, chest.x, chest.y, chest.name.as_str())),
            &region,
        );
        let signs = collect(
            world
                .signs
                .iter()
                .enumerate()
                .map(|(id, sign)| (id, sign.x, sign.y, sign.text.as_str())),
            &region,
        );
        Self { region, tiles, frame_important: world.frame_important.clone(), chests, signs }
    }

    fn split(self) -> (Self, Self) {
        let Self { region, tiles, frame_important, chests, signs } = self;
        let width = region.columns.len();
        let (first_region, second_region) = split_region(&region);
        let (first_tiles, second_tiles) = if region.rows.len() > 1 {
            let cut = first_region.rows.len() * width;
            let mut first_tiles = tiles;
            let second_tiles = first_tiles.split_off(cut);
            (first_tiles, second_tiles)
        } else {
            let mut first_tiles =
                Vec::with_capacity(first_region.columns.len() * region.rows.len());
            let mut second_tiles =
                Vec::with_capacity(second_region.columns.len() * region.rows.len());
            for row in tiles.chunks(width) {
                let left = first_region.columns.len();
                first_tiles.extend_from_slice(&row[..left]);
                second_tiles.extend_from_slice(&row[left..]);
            }
            (first_tiles, second_tiles)
        };
        let (first_chests, second_chests) = partition(chests, &first_region, &second_region);
        let (first_signs, second_signs) = partition(signs, &first_region, &second_region);
        (
            Self {
                region: first_region,
                tiles: first_tiles,
                frame_important: frame_important.clone(),
                chests: first_chests,
                signs: first_signs,
            },
            Self {
                region: second_region,
                tiles: second_tiles,
                frame_important,
                chests: second_chests,
                signs: second_signs,
            },
        )
    }
}

fn collect<'a>(
    entries: impl Iterator<Item = (usize, i32, i32, &'a str)>,
    region: &Region,
) -> Vec<Label> {
    entries
        .filter(|(_, x, y, _)| region.contains(*x, *y))
        .map(|(id, x, y, text)| Label { id, x, y, text: text.to_owned() })
        .collect()
}

fn partition(labels: Vec<Label>, first: &Region, second: &Region) -> (Vec<Label>, Vec<Label>) {
    let mut first_labels = Vec::new();
    let mut second_labels = Vec::new();
    for label in labels {
        if first.contains(label.x, label.y) {
            first_labels.push(label);
        } else if second.contains(label.x, label.y) {
            second_labels.push(label);
        }
    }
    (first_labels, second_labels)
}

pub(super) fn packets(
    job: Job,
    scratch: &mut Vec<u8>,
    fast: bool,
) -> Result<Vec<Box<[u8]>>, ClientError> {
    let mut packets = Vec::new();
    encode(job, scratch, fast, &mut packets)?;
    Ok(packets)
}

fn encode(
    job: Job,
    scratch: &mut Vec<u8>,
    fast: bool,
    out: &mut Vec<Box<[u8]>>,
) -> Result<(), ClientError> {
    match packet(&job, scratch, fast, true) {
        Ok(packet) => {
            out.push(packet);
            Ok(())
        }
        Err(ClientError::Protocol(ProtocolError::PacketTooLarge(_))) => {
            if job.region.columns.len() == 1 && job.region.rows.len() == 1 {
                warn!(
                    x = job.region.columns.start,
                    y = job.region.rows.start,
                    "dropping oversized tile label"
                );
                out.push(packet(&job, scratch, fast, false)?);
                Ok(())
            } else {
                let (first, second) = job.split();
                encode(first, scratch, fast, out)?;
                encode(second, scratch, fast, out)
            }
        }
        Err(error) => Err(error),
    }
}

fn split_region(region: &Region) -> (Region, Region) {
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
    job: &Job,
    scratch: &mut Vec<u8>,
    fast: bool,
    labels: bool,
) -> Result<Box<[u8]>, ClientError> {
    scratch.clear();
    write_stream(job, scratch, labels)?;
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

fn write_stream(job: &Job, out: &mut Vec<u8>, labels: bool) -> Result<(), ClientError> {
    let region = &job.region;
    let start_x: i32 = checked_usize(region.columns.start)?;
    let start_y: i32 = checked_usize(region.rows.start)?;
    let width: i16 = checked_usize(region.columns.len())?;
    let height: i16 = checked_usize(region.rows.len())?;
    out.extend_from_slice(&start_x.to_le_bytes());
    out.extend_from_slice(&start_y.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());

    write_tiles(job, out);
    if labels {
        write_labelled(out, &job.chests)?;
        write_labelled(out, &job.signs)?;
    } else {
        out.extend_from_slice(&0i16.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
    }
    out.extend_from_slice(&0i16.to_le_bytes());
    Ok(())
}

fn write_tiles(job: &Job, out: &mut Vec<u8>) {
    let mut tiles = job.tiles.iter();
    let Some(mut current) = tiles.next() else { return };
    let mut run = 0u16;
    for tile in tiles {
        if tile == current && run < u16::MAX && current.allows_batching() {
            run += 1;
        } else {
            current.write(out, &job.frame_important, run);
            current = tile;
            run = 0;
        }
    }
    current.write(out, &job.frame_important, run);
}

fn write_labelled(out: &mut Vec<u8>, labels: &[Label]) -> Result<(), ClientError> {
    let count: i16 = checked_usize(labels.len())?;
    out.extend_from_slice(&count.to_le_bytes());
    for label in labels {
        let id: i16 = checked_usize(label.id)?;
        let x: i16 = checked_i32(label.x)?;
        let y: i16 = checked_i32(label.y)?;
        for value in [id, x, y] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        Writer::new(out).string(&label.text)?;
    }
    Ok(())
}

fn checked_usize<T: TryFrom<usize>>(value: usize) -> Result<T, ClientError> {
    T::try_from(value).map_err(|_| ClientError::OutOfRange(i64::try_from(value).unwrap_or(i64::MAX)))
}

fn checked_i32<T: TryFrom<i32>>(value: i32) -> Result<T, ClientError> {
    T::try_from(value).map_err(|_| ClientError::OutOfRange(i64::from(value)))
}
