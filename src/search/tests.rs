use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

const HASH: &str = "1966fc4eb9eea95a466dc4d1460ceb6d0e63b2bf";

#[test]
fn torznab_preserves_categories_and_encodes_one_search() {
    let source = Indexer::new("",Kind::Torznab,"http://127.0.0.1:9117/torznab/api?cat=4000&t=tvsearch&q=old&apikey=x%26y&limit=2&offset=8&o=json#fragment","").unwrap();
    assert_eq!(source.name, "127.0.0.1");
    assert_eq!(&*source.key, "x&y");
    assert!(!source.endpoint.contains("apikey"));
    assert_eq!(
        source.url("élément + x&y").unwrap().as_str(),
        "http://127.0.0.1:9117/torznab/api?cat=4000&t=search&limit=100&q=%C3%A9l%C3%A9ment+%2B+x%26y&apikey=x%26y"
    );
    assert!(!source.url("").unwrap().query_pairs().any(|(k, _)| k == "q"));
}

#[test]
fn rss_filter_and_torznab_metadata() {
    let base = Url::parse("https://index.test/v1/feed").unwrap();
    let xml = format!(
        r#"<rss xmlns:torznab="http://torznab.com/schemas/2015/feed" xmlns:torrent="urn:torrent"><channel>
        <item><title><![CDATA[Linux & Démo]]></title>
          <torznab:attr name="seeders" value="17"/><torznab:attr name="peers" value="23"/>
          <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:{HASH}&amp;dn=Linux%20ISO"/>
          <enclosure url="file.torrent" length="12345" type="application/x-bittorrent"/>
        </item>
        <item><title>ISO</title><link>details</link><enclosure url="../download?id=1&amp;a=b" length="450"/></item>
        <item><title>Debian</title><torrent:infoHash>{HASH}</torrent:infoHash></item>
        <item><title>Invalid</title><link>file:///tmp/bad</link></item>
        <item><title>Invalid</title><link>magnet:?xt=urn:btih:{HASH}&amp;so=0-999999999</link></item>
    </channel></rss>"#
    );
    let all = feed::parse(1, &base, xml.as_bytes(), "").unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].title, "Linux & Démo");
    assert_eq!(
        (all[0].seeds, all[0].leeches, all[0].size),
        (Some(17), Some(6), Some(12345))
    );
    assert_eq!(all[0].link.scheme(), "magnet");
    assert_eq!(all[1].link.as_str(), "https://index.test/download?id=1&a=b");
    assert!(all[0].duplicate(&all[2]));
    assert_eq!(
        feed::parse(1, &base, xml.as_bytes(), "DÉMO  linux")
            .unwrap()
            .len(),
        1
    );
    assert!(
        feed::parse(1, &base, xml.as_bytes(), "no-match")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn invalid_responses_and_errors_do_not_expose_secrets() {
    let url = Url::parse("https://example.test/api?apikey=secret").unwrap();
    for data in [
        "<html>secret</html>",
        "<error code='100' description='secret'/>",
        "<rss><channel>secret</rss>",
        "<!DOCTYPE rss [<!ENTITY x 'secret'>]><rss><channel>&x;</channel></rss>",
        "<rss><channel><item><title>Check</title><link>http://127.0.0.1:8111/test</link></item></channel></rss>",
    ] {
        let error = feed::parse(0, &url, data.as_bytes(), "").err().unwrap();
        assert!(!error.to_string().contains("secret"));
    }
}

#[test]
fn remote_requires_ready_engine_and_cannot_redirect_into_lan() {
    for url in [
        "file:///tmp/rss",
        "ftp://example.test/",
        "http://example.test/",
        "https://a:b@example.test/",
    ] {
        assert!(Indexer::new("", Kind::Rss, url, "").is_err());
    }
    let source = Indexer::new(
        "",
        Kind::Rss,
        "https://example.test/rss?token=signed%2Babc",
        "",
    )
    .unwrap();
    let job = Job::spawn(1, 0, source.clone(), Task::Feed("word".into()), None);
    let err = job
        .result
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .err()
        .unwrap();
    assert!(err.to_string().contains("VPN"));
    let (commands, rx) = mpsc::channel();
    let engine = Engine {
        commands,
        events: mpsc::channel().1,
        ready: true,
    };
    let job = Job::spawn(2, 0, source, Task::Feed("word".into()), Some(&engine));
    assert!(
        matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Command::Fetch { request:2,url,torrent:false } if url=="https://example.test/rss?token=signed%2Babc")
    );
    job.reply
        .unwrap()
        .send(WebResponse::Redirect(
            "http://192.168.1.5:9999/admin".into(),
        ))
        .unwrap();
    let err = job
        .result
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .err()
        .unwrap();
    assert!(err.to_string().contains("bloqué"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn local_indexer_download_validates_torrent_and_magnet_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://localhost:{}/api",
        listener.local_addr().unwrap().port()
    );
    let source = Indexer::new("Test", Kind::Torznab, &url, "key").unwrap();
    let server = thread::spawn(move || {
        for (path, response) in [
            ("/api?t=search&limit=100&q=demo&apikey=key","200 OK\r\n\r\n<rss><channel><item><title>Demo</title><link>/demo</link></item><item><title>Magnet</title><link>/magnet</link></item></channel></rss>".into()),
            ("/demo", "200 OK\r\n\r\nd4:infod6:lengthi1e4:name8:demo.bin12:piece lengthi16384e6:pieces20:12345678901234567890ee".into()),
            ("/magnet", format!("302 Found\r\nLocation: magnet:?xt=urn:btih:{HASH}\r\n\r\n")),
        ] {
            let (mut client,_) = listener.accept().unwrap();
            let line = BufReader::new(&client).lines().next().unwrap().unwrap();
            assert_eq!(line,format!("GET {path} HTTP/1.1"));
            write!(client,"HTTP/1.0 {response}").unwrap();
        }
    });
    let run = |task| execute(0, &source, task, |_, _| panic!("unexpected remote fetch")).unwrap();
    let Outcome::Results(hits) = run(Task::Feed("demo".into())) else {
        panic!()
    };
    for (i, hit) in hits.iter().enumerate() {
        let Outcome::Added(data) = run(Task::Download(hit.link.clone())) else {
            panic!()
        };
        let item = hit.item(data).unwrap();
        if i == 0 {
            assert_eq!(item.total, 1);
            assert_eq!(item.name, "demo.bin");
        } else {
            assert_eq!(item.id, HASH);
            assert_eq!(item.name, "Magnet");
        }
        assert!(hit.item(Download::Torrent(b"<html/>".to_vec())).is_err());
    }
    server.join().unwrap();
}

#[test]
fn native_torznab_paths_are_not_jackett_prefixes() {
    for endpoint in [
        "https://c411.org/api",
        "https://c411.org/api/torznab",
        "https://c411.org/api/torznab/api",
    ] {
        let source = Indexer::new("", Kind::Torznab, endpoint, "test").unwrap();
        let url = source.url("demo").unwrap();
        assert_eq!(
            url.as_str(),
            "https://c411.org/api/torznab?t=search&limit=100&q=demo&apikey=test"
        );
        assert_eq!(source.endpoint.as_str(), endpoint);
    }
    let source = Indexer::new("", Kind::Torznab, "https://index.test/api/torznab", "").unwrap();
    assert_eq!(source.url("").unwrap().path(), "/api/torznab");
}

#[test]
fn gallery_keeps_original_links_and_matches_media_metadata() {
    let base = Url::parse("https://index.test/v1/feed?apikey=private").unwrap();
    let xml = r#"<rss xmlns:t="urn:torznab" xmlns:media="urn:media"><channel>
    <item><title>Metropolis.1927.MULTi.2160p.WEB-DL</title>
       <t:attr name="category" value="2000"/>
       <t:attr name="coverurl" value="/art/1.jpg"/>
       <t:attr name="imdbid" value="17136"/><link>/movie</link></item>
    <item><title>Demo.S02E03.VOSTFR.1080p.mkv</title>
       <t:attr name="poster" value="user.name"/>
       <media:group><media:thumbnail url="thumb.jpg"/></media:group><link>/show</link></item>
    <item><title>Notes 2023.pdf</title><enclosure type="image/jpeg" url="/book.jpg" length="108"/>
       <enclosure type="application/x-bittorrent" url="book.torrent" length="2048"/></item>
    <item><title>1917.2019.1080p</title><image><url>https://img.test/cover.png</url></image><link>/entry</link></item>
    <item><title>Document</title><media:content medium="image" url="/page.png"/><link>/document</link></item>
    </channel></rss>"#;
    let hits = feed::parse(0, &base, xml.as_bytes(), "").unwrap();
    let movie = &hits[0].media;
    assert_eq!(movie.title, "Metropolis");
    assert_eq!(movie.year, Some(1927));
    assert_eq!(movie.quality.as_deref(), Some("4K"));
    assert_eq!(movie.language.as_deref(), Some("MULTI"));
    assert_eq!(
        movie.cover.as_ref().unwrap().as_str(),
        "https://index.test/art/1.jpg"
    );
    assert_eq!(
        movie.imdb.as_ref().unwrap().as_str(),
        "https://images.metahub.space/poster/medium/tt0017136/img"
    );
    assert_eq!(movie.pictures().count(), 2);
    assert_eq!(hits[0].title, "Metropolis.1927.MULTi.2160p.WEB-DL");
    let show = &hits[1].media;
    assert_eq!(
        (&*show.title, show.kind, show.episode.as_deref()),
        ("Demo", "Série", Some("S02E03"))
    );
    assert_eq!(show.cover.as_ref().unwrap().path(), "/v1/thumb.jpg");
    let book = &hits[2];
    assert_eq!(book.link.path(), "/v1/book.torrent");
    assert_eq!(book.size, Some(2048));
    assert_eq!(book.media.cover.as_ref().unwrap().path(), "/book.jpg");
    assert_eq!(book.media.pictures().count(), 1);
    assert_eq!(book.media.title, "Notes 2023.pdf");
    assert_eq!(hits[3].media.title, "1917");
    assert_eq!(
        hits[3].media.cover.as_ref().unwrap().host_str(),
        Some("img.test")
    );
    assert_eq!(hits[4].media.cover.as_ref().unwrap().path(), "/page.png");
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let pixels = image::RgbaImage::from_pixel(w, h, image::Rgba([1, 2, 3, 255]));
    let mut buffer = std::io::Cursor::new(Vec::new());
    pixels
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    buffer.into_inner()
}

#[test]
fn artwork_uses_vpn_without_source_credentials_and_rejects_bad_images() {
    let src = Indexer::new("", Kind::Torznab, "https://index.test/api", "secret").unwrap();
    let make = || Task::Picture(Url::parse("https://img.test/1").unwrap());
    let response = |bytes| {
        execute(0, &src, make(), |url, torrent| {
            assert!(!torrent);
            assert_eq!(url.as_str(), "https://img.test/1");
            Ok(WebResponse::Data(BASE64_STANDARD.encode(&bytes)))
        })
    };
    let Outcome::Picture(image) = response(png(480, 720)).unwrap() else {
        panic!()
    };
    assert_eq!(image.as_bytes(0).unwrap().len(), 380 * 570 * 4);
    assert_eq!(image.as_bytes(0).unwrap()[..4], [3, 2, 1, 255]);
    for data in [
        png(1, 1),
        png(4100, 64),
        b"<html>not an image</html>".to_vec(),
    ] {
        assert!(response(data).is_err());
    }
    let xml = r#"<rss><channel><item><title>Test</title><coverurl>file:///tmp/x</coverurl>
    <image>http://127.0.0.1:8080/</image><imdbid>0001?secret</imdbid>
    <link>download</link></item></channel></rss>"#;
    let hits = feed::parse(0, &src.url("").unwrap(), xml.as_bytes(), "").unwrap();
    assert_eq!(hits[0].media.pictures().count(), 0);
    let redirect = execute(0, &src, make(), |_, _| {
        Ok(WebResponse::Redirect("http://127.0.0.1:9090/".into()))
    });
    assert!(redirect.is_err());
}

#[test]
fn movie_title_alone_never_triggers_a_picture_request() {
    let src = Indexer::new("", Kind::Torznab, "https://index.test/api", "secret").unwrap();
    let xml = "<rss><channel><item><title>Metropolis.1927.FRENCH.1080p-GROUP</title><link>movie</link></item></channel></rss>";
    let hits = feed::parse(0, &src.url("private search").unwrap(), xml.as_bytes(), "").unwrap();
    let movie = &hits[0].media;
    assert_eq!(movie.pictures().count(), 0);
}
