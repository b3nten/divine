use super::*;

// This is also exercised by RemoteTests.testLiveEventEnvelope in the Swift target.
#[test]
fn live_event_envelope() {
    let event = celeste_protocol::Event::new(
        ThreadId::from(1),
        EventKind::Delta {
            delta: celeste_core::Delta::Text {
                text: "Hello".into(),
            },
        },
    );
    assert_eq!(
        serde_json::to_value(ServerEvent::Agent(event)).unwrap(),
        serde_json::json!({
            "type":"agent", "data":{"thread":1, "kind":{"kind":"delta", "delta":{"kind":"text", "text":"Hello"}}}
        })
    );
}

#[test]
fn accepts_only_tailnet_addresses() {
    assert!(tailnet(Ipv4Addr::new(100, 64, 0, 1)));
    assert!(tailnet(Ipv4Addr::new(100, 127, 255, 254)));
    for ip in [
        "100.63.255.255",
        "100.128.0.0",
        "0.0.0.0",
        "192.168.0.1",
        "127.0.0.1",
    ] {
        assert!(!tailnet(ip.parse().unwrap()));
    }
}

#[tokio::test]
async fn listener_is_isolated_and_revocable() -> io::Result<()> {
    let config = tempfile::tempdir()?;
    let server = Server::load_or_init_in(config.path())
        .unwrap()
        .with_configured_workspace()
        .unwrap();
    let app = Arc::new(Sessions::new(server)?);
    let lease = start(app.clone(), Ipv4Addr::LOCALHOST).await?;
    let control = Control::default();
    let pair = lease.pairing.clone();
    let addr = pair.address;
    let url = |path: &str| format!("https://{addr}{path}");
    *control.lock().await = Some(lease);
    assert_eq!(status(Extension(control.clone())).await.0, Some(addr));
    // No bearer should be sent until we see the certificate from the pairing code.
    let client = reqwest::Client::builder()
        .no_proxy()
        .tls_info(true)
        .tls_danger_accept_invalid_certs(true)
        .build()
        .unwrap();
    let reply = client.get(url(WORKSPACES)).send().await.unwrap();
    assert_eq!(reply.status(), 401);
    let cert = reply
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .unwrap()
        .peer_certificate()
        .unwrap();
    assert_eq!(pair.fingerprint, fingerprint(cert));
    let client = reqwest::Client::builder()
        .no_proxy()
        .tls_certs_only([reqwest::Certificate::from_der(cert).unwrap()])
        .build()
        .unwrap();
    let denied = client
        .get(url(WORKSPACES))
        .bearer_auth("bad")
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 401);
    let project = tempfile::tempdir()?;
    let ws = app.create_workspace(project.path())?;
    let data = client
        .get(url(WORKSPACES))
        .bearer_auth(&pair.token)
        .send()
        .await
        .unwrap();
    assert_eq!(data.headers()[CACHE_CONTROL], "no-store");
    let listed: Vec<celeste_protocol::WorkspaceInfo> =
        serde_json::from_slice(&data.bytes().await.unwrap())?;
    assert!(listed.contains(&ws));
    for path in [REMOTE, AUTH, COMPLETIONS, TURNS] {
        let r = client
            .get(url(path))
            .bearer_auth(&pair.token)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404);
    }
    let _ = down(Extension(control.clone())).await;
    assert!(status(Extension(control.clone())).await.0.is_none());
    assert!(
        client
            .get(url(WORKSPACES))
            .bearer_auth(&pair.token)
            .send()
            .await
            .is_err()
    );
    let new_lease = start(app, Ipv4Addr::LOCALHOST).await?;
    assert_ne!(pair.token, new_lease.pairing.token);
    assert_ne!(pair.fingerprint, new_lease.pairing.fingerprint);
    Ok(())
}

#[tokio::test]
async fn local_control_is_opt_in_and_cannot_override_read_only() {
    for enabled in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        crate::Config {
            read_only_workspace: Some(root.path().to_owned()),
            ..Default::default()
        }
        .save(&dir.path().join(crate::Config::FILE_NAME))
        .unwrap();
        let server = Server::load_or_init_in(dir.path())
            .unwrap()
            .with_configured_workspace()
            .unwrap();
        let server = if enabled {
            server.with_remote_control()
        } else {
            server
        };
        let listener = server.bind().await.unwrap();
        let client = celeste_client::Client::local_in(dir.path()).unwrap();
        let task = tokio::spawn(listener.serve());
        if enabled {
            assert!(client.remote_status().await.unwrap().is_none());
            client.remote_down().await.unwrap();
            assert!(
                client
                    .remote_up()
                    .await
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("read_only_workspace")
            );
        } else {
            assert!(client.remote_status().await.is_err());
        }
        task.abort();
    }
}
