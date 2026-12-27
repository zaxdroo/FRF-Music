use serde_json::Value;
use std::collections::HashSet;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastDevice {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub location: String,
    pub control_url: String,
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    Some(xml[start..start + end].trim())
}

fn extract_avtransport_control(xml: &str, location: &str) -> Option<String> {
    let idx = xml.find("AVTransport")?;
    let tail = &xml[idx..];
    let rel = xml_tag(tail, "controlURL")?;
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return Some(rel.to_string());
    }
    let base = reqwest::Url::parse(location).ok()?;
    base.join(rel).ok().map(|u| u.to_string())
}

pub fn ssdp_probe_locations(timeout_ms: u64) -> Vec<String> {
    let mut locations = Vec::new();
    let mut seen = HashSet::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return locations;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));

    for st in [
        "urn:schemas-upnp-org:device:MediaRenderer:1",
        "urn:schemas-upnp-org:service:AVTransport:1",
    ] {
        let pkt = format!(
            "M-SEARCH * HTTP/1.1\r\n\
             HOST: 239.255.255.250:1900\r\n\
             MAN: \"ssdp:discover\"\r\n\
             MX: 2\r\n\
             ST: {st}\r\n\r\n"
        );
        let _ = sock.send_to(pkt.as_bytes(), "239.255.255.250:1900");
    }

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut buf = [0u8; 4096];
    while Instant::now() < deadline {
        match sock.recv_from(&mut buf) {
            Ok((n, _)) => {
                let txt = String::from_utf8_lossy(&buf[..n]);
                for line in txt.lines() {
                    let lower = line.trim().to_ascii_lowercase();
                    if let Some(rest) = lower.strip_prefix("location:") {
                        let orig_idx = line.find(':').map(|i| i + 1).unwrap_or(0);
                        let loc = line[orig_idx..].trim().to_string();
                        if !loc.is_empty() && seen.insert(loc.clone()) && !rest.is_empty() {
                            locations.push(loc);
                        }
                    }
                }
            }
            Err(_) => continue,
        }
    }
    locations
}

pub async fn discover_devices(client: &reqwest::Client) -> Vec<CastDevice> {
    let locs = tokio::task::spawn_blocking(|| ssdp_probe_locations(1600))
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for loc in locs.into_iter().take(12) {
        let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(2), client.get(&loc).send()).await else {
            continue;
        };
        let Ok(xml) = resp.text().await else {
            continue;
        };
        let Some(control_url) = extract_avtransport_control(&xml, &loc) else {
            continue;
        };
        let name = xml_tag(&xml, "friendlyName")
            .unwrap_or("DLNA / Smart TV")
            .to_string();
        let kind = xml_tag(&xml, "modelName")
            .unwrap_or("UPnP Renderer")
            .to_string();
        out.push(CastDevice {
            id: loc.clone(),
            name,
            kind,
            location: loc,
            control_url,
        });
    }
    let _ = Value::Null;
    out
}

async fn soap_call(
    client: &reqwest::Client,
    control_url: &str,
    action: &str,
    inner_body: &str,
) -> Result<(), String> {
    let envelope = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
        <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
        <s:Body>{inner_body}</s:Body></s:Envelope>"
    );
    let resp = tokio::time::timeout(
        Duration::from_secs(5),
        client
            .post(control_url)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header(
                "SOAPACTION",
                format!("\"urn:schemas-upnp-org:service:AVTransport:1#{action}\""),
            )
            .body(envelope)
            .send(),
    )
    .await
    .map_err(|_| "Cast device timed out".to_string())?
    .map_err(|e| format!("Cast network error: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("Device rejected {action}: HTTP {}", resp.status().as_u16()))
    }
}

pub async fn cast_audio_url(
    client: &reqwest::Client,
    dev: &CastDevice,
    stream_url: &str,
    title: &str,
    artist: &str,
) -> Result<(), String> {
    let meta = xml_escape(&format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\">\
         <item id=\"0\" parentID=\"-1\" restricted=\"1\">\
         <dc:title>{}</dc:title>\
         <upnp:artist>{}</upnp:artist>\
         <upnp:class>object.item.audioItem.musicTrack</upnp:class>\
         <res protocolInfo=\"http-get:*:audio/mp4:*\">{}</res>\
         </item></DIDL-Lite>",
        xml_escape(title),
        xml_escape(artist),
        xml_escape(stream_url)
    ));
    let set_body = format!(
        "<u:SetAVTransportURI xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\">\
         <InstanceID>0</InstanceID>\
         <CurrentURI>{}</CurrentURI>\
         <CurrentURIMetaData>{meta}</CurrentURIMetaData>\
         </u:SetAVTransportURI>",
        xml_escape(stream_url)
    );
    soap_call(client, &dev.control_url, "SetAVTransportURI", &set_body).await?;
    let play_body = "<u:Play xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\">\
        <InstanceID>0</InstanceID><Speed>1</Speed></u:Play>";
    soap_call(client, &dev.control_url, "Play", play_body).await
}

pub async fn stop_casting(client: &reqwest::Client, dev: &CastDevice) -> Result<(), String> {
    let body = "<u:Stop xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\"><InstanceID>0</InstanceID></u:Stop>";
    soap_call(client, &dev.control_url, "Stop", body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_avtransport_from_description_xml() {
        let xml = r#"
        <root>
          <device>
            <friendlyName>Living Room TV</friendlyName>
            <modelName>SmartTV</modelName>
            <serviceList>
              <service>
                <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>
                <controlURL>/upnp/control/AVTransport1</controlURL>
              </service>
            </serviceList>
          </device>
        </root>"#;
        let ctrl = extract_avtransport_control(xml, "http://192.168.1.50:1400/xml/device.xml").unwrap();
        assert_eq!(ctrl, "http://192.168.1.50:1400/upnp/control/AVTransport1");
        assert_eq!(xml_tag(xml, "friendlyName"), Some("Living Room TV"));
    }
}
