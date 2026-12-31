//! The shipped Adapter that reads a site.

use sha2::{Digest, Sha256};
use url::Url;

use crate::id::AdapterId;

const SITES: &[(&str, &[u64])] = &[
    ("animebytes", &[0x0f6b_ebe2_fb52_122c]),
    ("bhd", &[0x0729_9c0c_38b6_c84e]),
    ("btn", &[0x6d5f_a39a_a60a_56bb]),
    ("hdbits", &[0x5959_4323_920f_c93f]),
    ("nebulance", &[0x96bb_1dad_0eac_651e]),
    ("nexusphp", NEXUSPHP),
    ("ptp", &[0x2638_72cf_4eed_2039]),
    ("unit3d", UNIT3D),
];

const NEXUSPHP: &[u64] = &[
    0x0228_144a_0908_51e3,
    0x0993_d382_fc16_2eb6,
    0x0a51_0383_1100_fb66,
    0x0cce_fe83_bfc3_034d,
    0x1247_7784_08f6_a97c,
    0x1402_8126_834c_7bf2,
    0x19d2_4263_3854_7d90,
    0x3f38_d9f8_a9c1_1993,
    0x553c_1b67_b6ae_09c5,
    0x5dfd_e339_13b2_d69d,
    0x73ab_57f9_ccb8_4c50,
    0x7412_76f2_dfc1_37a0,
    0x78a0_dce6_8f8d_4256,
    0x802a_4b0c_4cc3_b654,
    0x8340_ce9f_8ddd_d660,
    0x85a5_7652_84f6_5b9a,
    0x89d8_07a2_2d14_2c6f,
    0x9664_261c_75d0_d4f1,
    0x9e6a_2043_a091_ab9c,
    0xa2e0_808e_4d50_78c9,
    0xa311_4987_d03b_623a,
    0xacca_d596_9708_2298,
    0xad9a_fd2b_9cc3_9639,
    0xb4cd_bd54_d732_fb06,
    0xc9b1_4e23_b439_9507,
    0xd4f4_82ea_1f3f_a817,
    0xd886_e7d0_eace_c488,
    0xd9bb_fae6_18a6_4a08,
    0xe455_246a_1ff3_7cf4,
    0xe67f_d8f1_5aa6_a8ee,
    0xecba_a35a_4088_2027,
    0xecea_5334_aa52_f790,
    0xf1f6_f26e_44ae_28d8,
];

const UNIT3D: &[u64] = &[
    0x048a_94a3_234a_2d33,
    0x05ec_70cc_a57c_51cd,
    0x0661_9fdb_c48f_b323,
    0x075e_9ec1_5569_8bae,
    0x09d2_24b7_64b1_7738,
    0x09e8_616c_8dc0_b269,
    0x0b5e_7c73_b80a_0cb3,
    0x0bb8_cacc_c549_4b2d,
    0x107d_f68a_d5fb_c6df,
    0x12c0_71a1_ed99_ec5d,
    0x138e_8de5_393b_0396,
    0x1968_d29d_a7a7_0816,
    0x1a87_2c4e_92d4_f276,
    0x1c5e_8b33_cc82_dba2,
    0x1fa4_4234_5aa0_966b,
    0x201a_0106_1d72_5433,
    0x23e7_a366_0480_8a4d,
    0x26fb_d3dc_4676_2af7,
    0x2904_c81d_ef41_b9ad,
    0x2a8a_6ddf_25f1_d401,
    0x2ae5_9c57_4c86_4c49,
    0x2afb_8a18_1e4e_5cbe,
    0x2d46_fdac_ed79_b695,
    0x2e6b_7c3c_5408_e74f,
    0x2f5c_a388_9769_0feb,
    0x3068_c137_9d0f_d247,
    0x3966_432d_c4df_7e50,
    0x3be9_2c16_ff3e_8647,
    0x3eaa_e275_7067_d158,
    0x4127_7f82_9e1f_214d,
    0x444d_6ea1_a1cc_e070,
    0x46de_a01f_d135_cd52,
    0x4706_e76d_fdb4_e75a,
    0x4ba5_7b2b_6937_6166,
    0x4be4_b70a_f142_3efa,
    0x4c53_413c_c1f1_6db4,
    0x501d_73c2_6e51_ca7b,
    0x51ea_4728_545b_4084,
    0x51fc_faea_ecb7_6d1a,
    0x52a8_9917_d26a_1699,
    0x530f_481f_5e12_b093,
    0x5c67_8eb4_7f74_6ffd,
    0x614e_4e52_83a9_224e,
    0x61ae_e9de_9194_de6e,
    0x64ea_0495_6193_56f3,
    0x6d23_0de7_db3b_4671,
    0x6f57_54ea_8faf_0a85,
    0x6fcf_5bc9_2988_c155,
    0x70ed_6bca_bd70_72c7,
    0x7193_08f2_ab12_7fbf,
    0x71da_4621_fcf6_d871,
    0x76ee_ba3d_bb39_8345,
    0x7990_1149_88c3_e34c,
    0x7afc_3de9_fae1_2fb6,
    0x7c9a_8e1e_366e_abf0,
    0x7caa_a0d8_d2ec_db58,
    0x7df4_0449_127f_c30c,
    0x7f21_ee72_b425_9e81,
    0x805f_a544_ce13_e108,
    0x87ac_5b8a_9947_caa3,
    0x883a_73e3_cbc3_f2f5,
    0x8971_ff53_c651_e45d,
    0x8e01_e20c_78c0_dad0,
    0x8e14_bf11_a6ab_6880,
    0x92d0_ec4f_72af_b6b7,
    0x93b1_9129_1dbe_fadb,
    0x953a_ba63_064c_09ef,
    0x953b_969b_b351_6105,
    0x95bd_1334_a91a_eb4b,
    0x9a89_789f_d78a_0674,
    0x9ad3_177d_645d_eb72,
    0x9be5_b208_25fa_5546,
    0x9d72_389e_3fe1_da6c,
    0xa284_c237_80c0_aba5,
    0xa774_8545_e53c_7b1c,
    0xa87d_fa53_1b8f_befc,
    0xaa28_8b09_ce47_b59f,
    0xadac_9b92_094f_fa10,
    0xae4f_ef32_e044_5e25,
    0xae78_8b68_5de9_746d,
    0xafe0_f753_e05b_b5d6,
    0xb180_68ee_dd30_9b2f,
    0xb46e_c501_5a35_7891,
    0xb83a_9a57_bd28_710b,
    0xba60_8309_d11b_837b,
    0xbdc6_d95f_31c6_9be9,
    0xc13d_db69_3d78_69ec,
    0xc156_c145_47e6_6ec1,
    0xc364_8b7b_53c5_ebf7,
    0xc3f6_2a75_9f2d_27a6,
    0xc9f2_ca8b_e993_8ee8,
    0xcb1e_1c67_9f45_0a7e,
    0xd018_de86_6028_c22c,
    0xd13b_c5cd_03ff_962f,
    0xd1a4_8279_1db0_fa02,
    0xd37e_388c_837b_e851,
    0xd3eb_eb50_b9a6_8ee1,
    0xd5b1_5dfe_a7b1_86a3,
    0xd6fe_386f_86d9_96e3,
    0xd76d_d1f0_9bf4_ee0a,
    0xd929_bcfd_334b_fc47,
    0xda19_f709_69e7_07ed,
    0xdaae_14ab_4b08_91f6,
    0xdb79_4844_403e_4d03,
    0xe120_1800_3e73_cdf0,
    0xe283_3d9d_7645_fd6a,
    0xe37a_b0fd_ac12_dd8f,
    0xe466_3e74_fa6e_a58f,
    0xe8a0_a843_c5e9_010d,
    0xf105_d87c_4946_cb95,
    0xf27b_069c_d752_09e2,
    0xf61c_c465_0466_42e7,
    0xfb8a_f237_d8cd_f7a8,
];

/// Made-up sites for tests.
#[cfg(any(test, feature = "fake"))]
const MADE_UP: &[(&str, &str)] = &[
    ("nexusphp", "nexusphp.example"),
    ("unit3d", "harbor.example"),
];
#[cfg(not(any(test, feature = "fake")))]
const MADE_UP: &[(&str, &str)] = &[];

/// The Adapter for the site at `url`, and the site's own address without its path, which may hold
/// a key.
pub fn known(url: &str) -> Option<(AdapterId, String)> {
    let root = root(url)?;
    let url = Url::parse(url).ok()?;
    let mut domain = url.domain()?.trim_end_matches('.');
    loop {
        if let Some(adapter) = adapter(domain) {
            return Some((AdapterId::new(adapter), root));
        }
        domain = domain.split_once('.')?.1;
    }
}

/// The scheme, host and port of an http(s) address.
pub fn root(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let web = matches!(url.scheme(), "http" | "https");
    web.then(|| format!("{}/", url.origin().ascii_serialization()))
}

fn adapter(domain: &str) -> Option<&'static str> {
    let [a, b, c, d, e, f, g, h, ..] = <[u8; 32]>::from(Sha256::digest(domain));
    let hash = u64::from_be_bytes([a, b, c, d, e, f, g, h]);
    let made_up = MADE_UP.iter().find(|(_, site)| *site == domain);
    let known = SITES.iter().find(|(_, sites)| sites.contains(&hash));
    (known.map(|(adapter, _)| *adapter)).or(made_up.map(|(adapter, _)| *adapter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_known_however_its_address_is_written() {
        let harbor = |root: &str| Some(("unit3d".to_owned(), root.to_owned()));
        for (url, expected) in [
            ("https://harbor.example", harbor("https://harbor.example/")),
            (
                "https://WWW.Harbor.Example/torrents?key=1",
                harbor("https://www.harbor.example/"),
            ),
            (
                "http://api.harbor.example.:8080/made-up-key",
                harbor("http://api.harbor.example.:8080/"),
            ),
            ("https://notharbor.example/", None),
            ("https://harbor.example.test/", None),
            ("http://127.0.0.1:9696/1/", None),
            ("ftp://harbor.example/", None),
            ("harbor.example", None),
        ] {
            let found = known(url).map(|(adapter, root)| (adapter.to_string(), root));
            assert_eq!(found, expected, "{url}");
        }
    }
}
