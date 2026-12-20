//! #2585: a Release's name and a file's headers state a codec in one enum.

use bowerbird_core::plugin::{ContainerReader as _, Parser as _};
use bowerbird_core::{Audio, Codec};
use bowerbird_files::process::HeaderReader;
use bowerbird_files::process::testing::sequence_header::Hevc;
use bowerbird_files::process::testing::{self, Track, Video};
use bowerbird_rules::parser::FilmParser;

/// Mutation: the Matroska reader mapping `A_TRUEHD` to E-AC-3, or `V_MPEGH/ISO/HEVC` to
/// H.264, fails it.
#[tokio::test]
async fn a_track_and_a_release_naming_the_same_codec_are_equal() {
    let name = "Quiet.Harbor.2021.2160p.UHD.BluRay.REMUX.HEVC.TrueHD.7.1-GRP";
    let named = FilmParser.parse(name).quality;
    let tracks = [Track {
        codec: "A_TRUEHD",
        channels: Some(8),
        ..Track::default()
    }];
    let video = Video {
        hevc: Some(Hevc::pq()),
        ..Video::uhd()
    };
    let file = testing::matroska_tracks(video, Some(41_708_333), &tracks);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("film.mkv");
    std::fs::write(&path, file).unwrap();
    let read = HeaderReader.read(&path).await.unwrap().unwrap().tracks;

    assert_eq!(read.video.unwrap().codec, named.codec);
    assert_eq!(named.codec, Some(Codec::H265));
    assert_eq!(read.audio[0].codec, named.audio);
    assert_eq!(named.audio, Some(Audio::TrueHd));
}
