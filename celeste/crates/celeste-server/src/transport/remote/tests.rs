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
    let open = || async {
        let listener = Server::load_or_init_in(config.path())
            .unwrap()
            .with_configured_workspace()
            .unwrap()
            .with_remote_control()
            .bind()
            .await
            .unwrap();
        let local = celeste_client::Client::local_in(config.path()).unwrap();
        (local, tokio::spawn(listener.serve()))
    };
    let (local, task) = open().await;
    assert!(local.remote_status().await.unwrap().is_none());
    let pair = local.remote_up().await.unwrap();
    let path = config.path().join(PAIRING_FILE);
    assert_eq!(path.metadata()?.mode() & 0o777, 0o600);
    let addr = pair.address;
    let url = |path: &str| format!("https://{addr}{path}");
    assert_eq!(local.remote_status().await.unwrap(), Some(addr));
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
    let ws = local.create_workspace(project.path()).await.unwrap();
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
    // Stop without revoking. A fresh server must accept the same pinned
    // client, including its original URL and bearer.
    task.abort();
    let _ = task.await;
    let (local, task) = open().await;
    assert_eq!(local.remote_status().await.unwrap(), Some(addr));
    let reply = client
        .get(url(WORKSPACES))
        .bearer_auth(&pair.token)
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 200);

    assert!(local.remote_up().await.unwrap().code() == pair.code());
    local.remote_down().await.unwrap();
    assert!(!path.exists());
    assert!(local.remote_status().await.unwrap().is_none());
    assert!(
        client
            .get(url(WORKSPACES))
            .bearer_auth(&pair.token)
            .send()
            .await
            .is_err()
    );
    task.abort();
    let _ = task.await;
    let (local, task) = open().await;
    assert!(local.remote_status().await.unwrap().is_none());
    let fresh = local.remote_up().await.unwrap();
    assert!(pair.token != fresh.token);
    assert_ne!(pair.fingerprint, fresh.fingerprint);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn failed_restore_preserves_the_pairing_until_offline_revocation() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let server = Server::load_or_init_in(dir.path()).unwrap();
    let app = Arc::new(Sessions::new(server)?);
    let lease = start(app.clone(), Ipv4Addr::LOCALHOST, None).await?;
    let pair = lease.pairing.clone();
    lease.stop().await;
    let path = dir.path().join(PAIRING_FILE);
    let saved = std::fs::read(&path)?;

    let offline = async { Err(io::Error::other("offline")) };
    assert!(restore(app.clone(), offline).await.is_err());
    let changed = async { Ok(Ipv4Addr::new(100, 64, 1, 2)) };
    assert!(restore(app.clone(), changed).await.is_err());
    let busy = TcpListener::bind(pair.address).await?;
    let ip = || async { Ok(Ipv4Addr::LOCALHOST) };
    assert!(restore(app.clone(), ip()).await.is_err());
    assert!(std::fs::read(&path)? == saved);
    drop(busy);
    let lease = restore(app, ip()).await?.unwrap();
    assert!(lease.pairing.code() == pair.code());
    lease.stop().await;

    crate::server::revoke_remote_offline(dir.path()).unwrap();
    assert!(!path.exists());
    Ok(())
}

#[test]
fn refuses_exposed_or_invalid_saved_credentials() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(PAIRING_FILE);
    std::fs::create_dir(path.parent().unwrap())?;
    save(
        &path,
        &Identity::generate(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 12345))?,
    )?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    assert!(Identity::load(dir.path()).is_err());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    std::fs::write(&path, "broken")?;
    assert!(Identity::load(dir.path()).is_err());
    revoke(dir.path())?;
    assert!(Identity::load(dir.path())?.is_none());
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
        let path = dir.path().join(PAIRING_FILE);
        save(
            &path,
            &Identity::generate(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 12345)).unwrap(),
        )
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
            assert!(!path.exists());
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
