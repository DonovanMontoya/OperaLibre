use crate::models::{AuthUser, Book, BookProgress, Chapter, Track};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
use urlencoding::encode;

const TICKS: f64 = 10_000_000.0;

#[derive(Clone)]
pub struct Jellyfin {
    pub base: String,
    pub(super) token: String,
    pub can_download: bool,
    pub device: String,
}

fn field<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}
fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn seconds(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default().max(0.) / TICKS
}
fn author(item: &Value) -> String {
    field(item, "AlbumArtist")
        .map(String::from)
        .unwrap_or_else(|| {
            items(item, "Artists")
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
}
fn key(item: &Value) -> String {
    if let Some(id) = field(item, "AlbumId") {
        return id.into();
    }
    if let Some(album) = field(item, "Album") {
        return format!("{}:{album}", author(item));
    }
    field(item, "Id").unwrap_or_default().into()
}
fn filename(item: &Value) -> String {
    let name = field(item, "Path")
        .and_then(|p| p.rsplit(['/', '\\']).next())
        .or_else(|| field(item, "Name"))
        .unwrap_or("Audio");
    if name.rsplit_once('.').is_some_and(|(_, s)| {
        !s.is_empty() && s.len() <= 8 && s.chars().all(|c| c.is_ascii_alphanumeric())
    }) {
        return name.into();
    }
    match field(item, "Container")
        .or_else(|| field(&item["MediaSources"][0], "Container"))
        .and_then(|c| c.split(',').next())
    {
        Some(ext) => format!("{name}.{}", ext.trim().to_ascii_lowercase()),
        None => name.into(),
    }
}
fn progress(group: &[&Value], tracks: &[Track]) -> Option<BookProgress> {
    let total = tracks
        .iter()
        .map(|t| t.duration_seconds)
        .sum::<Option<f64>>();
    let first = group.iter().position(|i| i["UserData"]["Played"] != true);
    let latest = group
        .iter()
        .enumerate()
        .filter(|(_, i)| {
            let data = &i["UserData"];
            seconds(&data["PlaybackPositionTicks"]) > 0.
                || (data["Played"] != true && field(data, "LastPlayedDate").is_some())
        })
        .max_by_key(|(_, i)| field(&i["UserData"], "LastPlayedDate"))
        .map(|(i, _)| i);
    let index = latest.or(first).unwrap_or(group.len() - 1);
    let pos = tracks[..index]
        .iter()
        .filter_map(|t| t.duration_seconds)
        .sum::<f64>()
        + seconds(&group[index]["UserData"]["PlaybackPositionTicks"]);
    if latest.is_none() && first == Some(0) {
        return None;
    }
    let finished = first.is_none();
    let pos = if finished { total.unwrap_or(pos) } else { pos };
    Some(BookProgress {
        status: if finished { "finished" } else { "inProgress" }.into(),
        finished_override: finished.then_some(true),
        book_position_seconds: pos,
        duration_seconds: total,
        remaining_seconds: total.map(|t| (t - pos).max(0.)),
        percent_complete: total.map(|t| (100. * pos / t).min(100.)),
        updated_at: group
            .iter()
            .filter_map(|i| field(&i["UserData"], "LastPlayedDate"))
            .max()
            .unwrap_or_default()
            .into(),
    })
}

fn books(data: &Value, server: &str) -> Result<Vec<Book>, String> {
    let mut groups = BTreeMap::<String, Vec<&Value>>::new();
    for item in data["Items"].as_array().ok_or("Missing Jellyfin items")? {
        if field(item, "Id").is_some() {
            groups.entry(key(item)).or_default().push(item);
        }
    }
    let mut result = vec![];
    for (group, mut records) in groups {
        records.sort_by_key(|i| {
            (
                i["ParentIndexNumber"].as_u64().unwrap_or_default(),
                i["IndexNumber"].as_u64().unwrap_or_default(),
                field(i, "Name"),
            )
        });
        let first = records[0];
        let cover = ["PrimaryImageItemId", "AlbumId", "Id"]
            .into_iter()
            .find_map(|k| field(first, k))
            .map(|v| {
                format!(
                    "/Items/{}/Images/Primary?fillHeight=600&quality=90",
                    encode(v)
                )
            });
        let narrators = items(first, "People")
            .iter()
            .filter(|p| {
                ["Role", "Type"]
                    .iter()
                    .any(|k| field(p, k).is_some_and(|v| v.to_lowercase().contains("narrator")))
            })
            .filter_map(|p| field(p, "Name"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut book:Book=serde_json::from_value(json!({
            "id":format!("jf-{:016x}",super::hash(&format!("{server}\n{group}"))),
            "title":field(first,"Album").or_else(||field(first,"Name")).unwrap_or("Untitled audiobook"),
            "author":author(first),"narrator":narrators,"coverArtUrl":cover,
            "description":field(first,"Overview"),"genres":items(first,"Genres"),
            "publishedDate":field(first,"PremiereDate").filter(|s|!s.starts_with("0001-")).map(String::from).or_else(||first["ProductionYear"].as_u64().map(|v|v.to_string())),
            "asin":field(&first["ProviderIds"],"Audible").or_else(||field(&first["ProviderIds"],"ASIN")),
            "addedAt":records.iter().filter_map(|i|field(i,"DateCreated")).min().unwrap_or_default(),
            "metadata":{"album":field(first,"Album"),"publisher":field(&first["Studios"][0],"Name")}
        })).map_err(|e|e.to_string())?;
        let mut offset = 0.;
        for (index, item) in records.iter().enumerate() {
            let id = field(item, "Id").unwrap_or_default();
            let duration = seconds(&item["RunTimeTicks"]);
            let mut chapters = vec![];
            let list = items(item, "Chapters");
            for (n, c) in list.iter().enumerate() {
                let start = seconds(&c["StartPositionTicks"]);
                let end = list
                    .get(n + 1)
                    .map(|e| seconds(&e["StartPositionTicks"]))
                    .unwrap_or(duration);
                if start >= end {
                    continue;
                }
                chapters.push(Chapter {
                    id: format!("{id}-{n}"),
                    title: field(c, "Name")
                        .map(String::from)
                        .unwrap_or_else(|| format!("Chapter {}", n + 1)),
                    track_id: id.into(),
                    track_index: index,
                    start_seconds: offset + start,
                    end_seconds: Some(offset + end),
                    source: "jellyfin".into(),
                });
            }
            book.chapters.extend(chapters.iter().cloned());
            book.tracks.push(Track {
                id: id.into(),
                title: field(item, "Name").unwrap_or(&book.title).into(),
                file_name: filename(item),
                index,
                duration_seconds: (duration > 0.).then_some(duration),
                stream_url: format!("/Audio/{}/stream?static=true", encode(id)),
                download_url: Some(format!("/Items/{}/Download", encode(id))),
                chapters,
                metadata: book.metadata.clone(),
            });
            offset += duration;
        }
        book.track_count = book.tracks.len();
        book.duration_seconds = book.tracks.iter().map(|t| t.duration_seconds).sum();
        book.progress = progress(&records, &book.tracks);
        result.push(book);
    }
    result.sort_by_cached_key(|b| b.title.to_lowercase());
    Ok(result)
}

impl Jellyfin {
    fn request(
        &self,
        path: &str,
        body: Option<Value>,
        delete: bool,
    ) -> Result<ureq::http::Response<ureq::Body>, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(if path.ends_with("/Download") {
                3600
            } else if path.contains("&ids=") {
                3
            } else {
                15
            })))
            .build()
            .into();
        let url = format!("{}{path}", self.base);
        let mut header = format!(
            "MediaBrowser Client=\"OperaLibre\", Device=\"macOS\", DeviceId=\"{}\", Version=\"{}\"",
            self.device,
            env!("CARGO_PKG_VERSION")
        );
        if !self.token.is_empty() {
            if self.token.contains(['"', '\\', '\r', '\n']) {
                return Err("Invalid Jellyfin token".into());
            }
            header.push_str(&format!(", Token=\"{}\"", self.token));
        }
        let response = if delete {
            agent.delete(&url).header("Authorization", header).call()
        } else if let Some(v) = body {
            agent
                .post(&url)
                .header("Authorization", header)
                .send_json(v)
        } else {
            agent.get(&url).header("Authorization", header).call()
        };
        let response = response.map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("Jellyfin returned HTTP {code}"),
            _ => format!("Jellyfin request failed ({e})"),
        })?;
        if !response.status().is_success() {
            return Err(format!(
                "Unexpected Jellyfin response {}",
                response.status()
            ));
        }
        Ok(response)
    }
    fn json(&self, path: &str, body: Option<Value>) -> Result<Value, String> {
        self.request(path, body, false)?
            .body_mut()
            .with_config()
            .limit(128 * 1024 * 1024)
            .read_json()
            .map_err(|_| "Invalid Jellyfin response".into())
    }
    pub fn identity(&self) -> Result<String, String> {
        field(&self.json("/System/Info/Public", None)?, "Id")
            .map(String::from)
            .ok_or("Not a Jellyfin server".into())
    }
    pub fn user(&mut self, login: Option<(&str, &str)>) -> Result<AuthUser, String> {
        let user = if let Some((name, pw)) = login {
            let response = self.json(
                "/Users/AuthenticateByName",
                Some(json!({"Username":name,"Pw":pw})),
            )?;
            self.token = field(&response, "AccessToken")
                .ok_or("Missing Jellyfin access token")?
                .into();
            response["User"].clone()
        } else {
            self.json("/Users/Me", None)?
        };
        self.can_download = user["Policy"]["EnableContentDownloading"] == true;
        let id = field(&user, "Id").ok_or("Jellyfin user ID missing")?;
        let name = field(&user, "Name").ok_or("Jellyfin user name missing")?;
        serde_json::from_value(json!({"id":id,"username":name})).map_err(|e| e.to_string())
    }
    pub fn library(&self, user: &str, server: &str) -> Result<Vec<Book>, String> {
        let path = format!(
            "/Items?userId={}&recursive=true&includeItemTypes=AudioBook&fields=Path,MediaSources,Overview,Genres,People,ProviderIds,Studios,Chapters,DateCreated,PrimaryImageAspectRatio&enableImages=true&enableUserData=true&sortBy=SortName&sortOrder=Ascending",
            encode(user)
        );
        books(&self.json(&path, None)?, &format!("{server}/{user}"))
    }
    pub fn resume(&self, user: &str, book: &Book) -> Option<BookProgress> {
        if book.tracks.is_empty() {
            return None;
        }
        let ids = book
            .tracks
            .iter()
            .map(|t| encode(&t.id))
            .collect::<Vec<_>>()
            .join(",");
        let path = format!(
            "/Items?userId={}&ids={ids}&enableUserData=true",
            encode(user)
        );
        let data = self.json(&path, None).ok()?;
        let by_id = items(&data, "Items")
            .iter()
            .filter_map(|item| Some((field(item, "Id")?, item)))
            .collect::<BTreeMap<_, _>>();
        // The server can return tracks in a different order. Never infer a rewind from a partial result.
        let ordered = book
            .tracks
            .iter()
            .map(|t| by_id.get(t.id.as_str()).copied())
            .collect::<Option<Vec<_>>>()?;
        progress(&ordered, &book.tracks)
    }
    pub fn cover(&self, path: &str) -> Result<Vec<u8>, String> {
        self.request(path, None, false)?
            .body_mut()
            .with_config()
            .limit(12 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())
    }
    pub fn stream(&self, track: &Track) -> (String, String) {
        (
            format!(
                "{}/Audio/{}/stream?static=true",
                self.base,
                encode(&track.id)
            ),
            self.token.clone(),
        )
    }
    pub fn report(&self, event: &str, id: &str, position: f64, paused: bool) -> Result<(), String> {
        let body = json!({"ItemId":id,"PositionTicks":(position*TICKS).round() as u64,"IsPaused":paused,"PlayMethod":"DirectPlay","CanSeek":true});
        self.request(&format!("/Sessions/Playing{event}"), Some(body), false)
            .map(drop)
    }
    pub fn completion(&self, ids: &[String], finished: bool) -> Result<(), String> {
        for id in ids {
            self.request(
                &format!("/UserPlayedItems/{}", encode(id)),
                finished.then(|| json!({})),
                !finished,
            )?;
        }
        Ok(())
    }
    pub fn logout(&self) {
        let _ = self.request("/Sessions/Logout", Some(json!({})), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jellyfin_tracks_chapters_and_rewind_share_a_book_clock() {
        let items = json!({"Items":[
            {"AlbumId":"1","Id":"b","IndexNumber":2,"Name":"two","Album":"Book","Container":"m4b","RunTimeTicks":5000000000u64,"Chapters":[{"Name":"Later","StartPositionTicks":10000000}],"UserData":{"LastPlayedDate":"2026-04-05","PlaybackPositionTicks":120000000}},
            {"AlbumId":"1","Id":"a","IndexNumber":1,"Album":"Book","Name":"one","RunTimeTicks":3000000000u64,"UserData":{"LastPlayedDate":"2026-05-05","PlaybackPositionTicks":0}}
        ]});
        let list = books(&items, "server").unwrap();
        let b = &list[0];
        assert_eq!(list.len(), 1);
        assert_eq!(b.tracks[1].file_name, "two.m4b");
        assert_eq!(b.chapters[0].start_seconds, 301.);
        assert_eq!(b.progress.as_ref().unwrap().book_position_seconds, 0.);
        assert_eq!(b.duration_seconds, Some(800.));
        assert_ne!(b.id, books(&items, "other").unwrap()[0].id);
    }
}

impl Jellyfin {
    pub fn download(
        &self,
        book: &Book,
        dir: &std::path::Path,
        slot: &crate::offline::DownloadSlot,
        progress: impl Fn(f32),
    ) -> Result<u64, String> {
        use std::fs;
        if !self.can_download {
            return Err("This Jellyfin account cannot download audio.".into());
        }
        let convert = |e: std::io::Error| e.to_string();
        let staging = dir.with_extension(format!("download-{}", crate::api::next_write_ms()));
        fs::create_dir_all(&staging).map_err(convert)?;
        let result = (|| {
            let mut manifest = crate::offline::OfflineManifest {
                book_id: book.id.clone(),
                track_files: vec![],
                has_reading_file: false,
                has_sync_file: false,
                total_bytes: 0,
            };
            for (index, track) in book.tracks.iter().enumerate() {
                if slot.cancelled() {
                    return Err("Download canceled".into());
                }
                let ext = std::path::Path::new(&track.file_name)
                    .extension()
                    .and_then(|s| s.to_str())
                    .filter(|s| s.len() <= 8 && s.chars().all(|c| c.is_ascii_alphanumeric()))
                    .unwrap_or("m4b");
                let name = format!("track-{index}.{ext}");
                let mut file = fs::File::create_new(staging.join(&name)).map_err(convert)?;
                let mut response = self.request(
                    &format!("/Items/{}/Download", encode(&track.id)),
                    None,
                    false,
                )?;
                let mut reader = response.body_mut().as_reader();
                let size = std::io::copy(&mut reader, &mut file).map_err(convert)?;
                if size == 0 {
                    return Err("Empty Jellyfin track".into());
                }
                manifest.track_files.push(name);
                manifest.total_bytes += size;
                progress((index + 1) as f32 / book.tracks.len() as f32);
            }
            if slot.cancelled() {
                return Err("Download canceled".into());
            }
            crate::offline::write_manifest(&staging, &manifest)?;
            fs::rename(&staging, dir).map_err(convert)?;
            Ok(manifest.total_bytes)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        result
    }
}

#[cfg(test)]
mod contract {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[test]
    fn jellyfin_login_library_audio_download_and_progress_use_scoped_credentials() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        let marker = format!("token-{}", crate::api::next_write_ms());
        let token = marker.clone();
        let server = std::thread::spawn(move || {
            for (n,(route,response)) in [
                ("GET /System/Info/Public",json!({"Id":"home"}).to_string()),
                ("POST /Users/AuthenticateByName",json!({"User":{"Id":"u","Name":"reader","Policy":{"EnableContentDownloading":true}},"AccessToken":token}).to_string()),
                ("GET /Items?userId=u&",json!({"Items":[{"Id":"t","Name":"Reading","RunTimeTicks":6000000000u64,"Container":"m4b"}]}).to_string()),
                ("GET /Items?userId=u&ids=t",json!({"Items":[{"Id":"t","UserData":{"PlaybackPositionTicks":125000000}}]}).to_string()),
                ("GET /Items/t/Download","media".into()),
                ("POST /Sessions/Playing ",String::new()),
                ("POST /Sessions/Playing/Progress ",String::new()),
                ("POST /Sessions/Playing/Stopped ",String::new()),
                ("POST /UserPlayedItems/t ",String::new()),
                ("DELETE /UserPlayedItems/t ",String::new()),
                ("POST /Sessions/Logout ",String::new())
            ].into_iter().enumerate(){
                let (mut connection,_)=socket.accept().unwrap();
                connection.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut reader=BufReader::new(&connection);
                let mut headline=String::new();
                reader.read_line(&mut headline).unwrap();
                assert!(headline.starts_with(route),"{headline}");
                assert!(!headline.contains(&token));
                let mut size=0;
                let mut auth=None;
                loop{
                    let mut line=String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty(){break;}
                    let (key,value)=line.split_once(':').unwrap();
                    if key.eq_ignore_ascii_case("Content-Length"){size=value.trim().parse::<usize>().unwrap();}
                    if key.eq_ignore_ascii_case("Authorization"){auth=Some(value.trim().to_owned());}
                }
                let auth=auth.unwrap();
                assert!(auth.starts_with("MediaBrowser "));
                assert_eq!(auth.contains(&token),n>=2);
                let mut body=vec![0;size];
                reader.read_exact(&mut body).unwrap();
                if (5..=7).contains(&n){
                    let payload:Value=serde_json::from_slice(&body).unwrap();
                    assert_eq!(payload["ItemId"],"t");
                    assert_eq!(payload["PositionTicks"],125000000);
                }
                write!(connection,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",response.len(),response).unwrap();
            }
        });
        let mut client = super::super::jelly(&base, 1, String::new());
        let id = client.identity().unwrap();
        let secret = crate::api::next_write_ms().to_string();
        let user = client.user(Some(("reader", &secret))).unwrap();
        let book = client.library(&user.id, &id).unwrap().remove(0);
        assert_eq!(
            client
                .resume(&user.id, &book)
                .unwrap()
                .book_position_seconds,
            12.5
        );
        let (url, credential) = client.stream(&book.tracks[0]);
        assert_eq!(url, format!("{base}/Audio/t/stream?static=true"));
        assert_eq!(credential, marker);
        assert!(!serde_json::to_string(&book).unwrap().contains(&marker));
        let dir = std::env::temp_dir().join(format!(
            "jelly-audio-{}-{}",
            std::process::id(),
            crate::api::next_write_ms()
        ));
        let slot = crate::offline::claim_download(&book.id).unwrap();
        assert!(client.can_download);
        let mut restricted = client.clone();
        restricted.can_download = false;
        assert!(restricted.download(&book, &dir, &slot, |_| {}).is_err());
        assert!(!dir.exists());
        assert_eq!(client.download(&book, &dir, &slot, |_| {}).unwrap(), 5);
        assert_eq!(std::fs::read(dir.join("track-0.m4b")).unwrap(), b"media");
        std::fs::remove_dir_all(dir).unwrap();
        for event in ["", "/Progress", "/Stopped"] {
            client.report(event, "t", 12.5, false).unwrap();
        }
        client.completion(&["t".into()], true).unwrap();
        client.completion(&["t".into()], false).unwrap();
        client.logout();
        server.join().unwrap();
    }
}
