#![deny(unsafe_code)]

use savor_auth::netscape::NetscapeCookieParser;
use savor_domain::template::Template;
use savor_media::dash::parser::parse_mpd;
use savor_media::hls::parser::parse_hls_playlist;

/// Gerador simples e determinístico de sequências pseudo-aleatórias para fuzzing sem dependências pesadas.
struct PseudoRng {
    state: u64,
}

impl PseudoRng {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.state >> 32) as u32
    }

    fn gen_string(&mut self, len: usize) -> String {
        let chars: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 \t\r\n#{}[]<>=/\\:;.,\"'-%+*&?!@$^~`\0\u{FFFF}".chars().collect();
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            let idx = (self.next_u32() as usize) % chars.len();
            s.push(chars[idx]);
        }
        s
    }
}

#[test]
fn test_fuzz_netscape_cookie_parser_never_panics() {
    let parser = NetscapeCookieParser::new();
    let mut rng = PseudoRng::new(0x123456789ABCDEF0);

    let long_str = "A".repeat(10_000);
    let edge_cases = [
        "",
        "\n\n\r\n\t   \n",
        "# Netscape HTTP Cookie File\n",
        "#HttpOnly_\n",
        "#HttpOnly_.example.com\tTRUE\t/\tTRUE\t2147483647\tsid\tval\n",
        "domain\tnot_bool\t/\tTRUE\t12345\tname\tval\n",
        "domain\tTRUE\t/\tTRUE\tinvalid_timestamp\tname\tval\n",
        "domain\tTRUE\t/\tTRUE\t-99999999999999999999\tname\tval\n",
        "a\tb\tc\td\te\tf\tg\th\ti\tj\tk\tl\tm\n",
        "\0\0\0\t\0\0\t\0\t\0\t\0\t\0\t\0\n",
        long_str.as_str(),
    ];

    for case in edge_cases {
        let _ = parser.parse(case, Some(100_000));
    }

    // 100 iterações de fuzzing com strings aleatórias
    for i in 0..100 {
        let len = (rng.next_u32() as usize) % 2048 + 1;
        let random_str = rng.gen_string(len);
        let _ = parser.parse(&random_str, Some(100_000 + i as i64));
    }
}

#[test]
fn test_fuzz_hls_playlist_parser_never_panics() {
    let mut rng = PseudoRng::new(0xDEADBEEFCAFEBABE);

    let rep_str = "#EXTINF:1.0,\nseg.ts\n".repeat(500);
    let long_manifest = format!("#EXTM3U\n{rep_str}");

    let edge_cases = [
        "",
        "#EXTM3U",
        "#EXTM3U\n",
        "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10.0,\nsegment.ts\n#EXT-X-ENDLIST",
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=invalid,RESOLUTION=99999x99999\nvariant.m3u8",
        "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0xZZZZZZZZ\n#EXTINF:5.0,\nseg1.ts",
        "#EXTM3U\n#EXT-X-BYTERANGE:not_a_number@not_offset\nseg.ts",
        "#EXTM3U\n#EXTINF:-1000.0,\n",
        long_manifest.as_str(),
    ];

    for case in edge_cases {
        let _ = parse_hls_playlist(case);
    }

    // Fuzzing com strings pseudo-aleatórias
    for _ in 0..100 {
        let len = (rng.next_u32() as usize) % 2048 + 1;
        let mut random_str = "#EXTM3U\n".to_string();
        random_str.push_str(&rng.gen_string(len));
        let _ = parse_hls_playlist(&random_str);
    }
}

#[test]
fn test_fuzz_dash_mpd_parser_never_panics() {
    let mut rng = PseudoRng::new(0xFEEDFACE01234567);

    let rep_str =
        "<AdaptationSet><Representation id=\"1\" bandwidth=\"100\"/></AdaptationSet>".repeat(50);
    let long_mpd = format!("<MPD><Period>{rep_str}</Period></MPD>");

    let edge_cases = [
        "",
        "<MPD>",
        "<MPD></MPD>",
        "<?xml version=\"1.0\"?><MPD mediaPresentationDuration=\"PT1H30M\" minBufferTime=\"PT1.5S\"></MPD>",
        "<MPD mediaPresentationDuration=\"INVALID_DURATION\"><Period><AdaptationSet mimeType=\"video/mp4\"><Representation id=\"1\" bandwidth=\"1000000\"/></AdaptationSet></Period></MPD>",
        "<MPD><Period><AdaptationSet><SegmentTemplate timescale=\"invalid\" media=\"chunk_$Number$.m4s\"/></AdaptationSet></Period></MPD>",
        "<MPD><ContentProtection schemeIdUri=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"/></MPD>",
        long_mpd.as_str(),
    ];

    for case in edge_cases {
        let _ = parse_mpd(case);
    }

    // Fuzzing com XML pseudo-aleatório
    for _ in 0..100 {
        let len = (rng.next_u32() as usize) % 2048 + 1;
        let mut random_xml = "<MPD>".to_string();
        random_xml.push_str(&rng.gen_string(len));
        random_xml.push_str("</MPD>");
        let _ = parse_mpd(&random_xml);
    }
}

#[test]
fn test_fuzz_template_parser_never_panics() {
    let mut rng = PseudoRng::new(0xCAFED00D11223344);

    let long_template = "{var}".repeat(500);

    let edge_cases = [
        "",
        "{}",
        "{{{",
        "}}}",
        "{}{}{}",
        "foo/{bar}/{baz}.mp4",
        "Downloads/{platform}/{id}_{title}.{ext}",
        "{a {b {c}}}",
        "{{{{nested}}}}",
        long_template.as_str(),
    ];

    for case in edge_cases {
        let _ = Template::parse(case);
    }

    // Fuzzing com strings de template pseudo-aleatórias
    for _ in 0..100 {
        let len = (rng.next_u32() as usize) % 1024 + 1;
        let random_template = rng.gen_string(len);
        let _ = Template::parse(&random_template);
    }
}
