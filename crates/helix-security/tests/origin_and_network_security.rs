//! Milestone 1 verification for `helix-security`: Origin/Site, Secure Contexts,
//! `about:blank` inheritance, `file://` isolation, `blob:` registry, PNA (incl. IPv4-mapped IPv6),
//! Mixed Content, and `RendererCapabilities`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use helix_core::{OriginGenerator, SecurityOrigin};
use helix_security::{
    classify_ip, classify_origin_address_space, evaluate_mixed_content,
    is_potentially_trustworthy_origin, is_same_site, registrable_domain, validate_ip_access,
    BlobUrlRegistry, DocumentOriginContext, IpAddressSpace, MixedContentDecision,
    PrivateNetworkPolicy, RendererCapabilities, Site, SubresourceCategory,
};
use url::Url;

#[test]
fn site_and_registrable_domain_enforce_schemeful_same_site() {
    assert_eq!(registrable_domain("a.b.example.com"), "example.com");
    assert_eq!(registrable_domain("sub.app.co.uk."), "app.co.uk");
    assert_eq!(registrable_domain("portal.hcm.edu.vn"), "hcm.edu.vn");
    assert_eq!(registrable_domain("127.0.0.1"), "127.0.0.1");
    assert_eq!(registrable_domain("[::1]"), "::1");
    assert_eq!(registrable_domain("app.localhost"), "localhost");

    let https_a = SecurityOrigin::tuple("https", "a.example.com", None).unwrap();
    let https_b = SecurityOrigin::tuple("https", "b.example.com", None).unwrap();
    let insecure_b = SecurityOrigin::tuple("http", "b.example.com", None).unwrap();
    let other = SecurityOrigin::tuple("https", "evil.org", None).unwrap();
    assert!(is_same_site(&https_a, &https_b));
    assert!(!is_same_site(&https_a, &insecure_b));
    assert!(!is_same_site(&https_a, &other));

    let mut gen = OriginGenerator::new();
    let op1 = Site::from_origin(&gen.new_opaque());
    let op2 = Site::from_origin(&gen.new_opaque());
    assert!(!op1.is_same_site(&op2));
}

#[test]
fn secure_context_about_blank_file_and_blob_isolation() {
    let mut gen = OriginGenerator::new();
    let https = SecurityOrigin::tuple("https", "example.com", None).unwrap();
    let http = SecurityOrigin::tuple("http", "example.com", None).unwrap();
    let loopback = SecurityOrigin::tuple("http", "127.0.0.1", Some(8080)).unwrap();
    let sub_localhost = SecurityOrigin::tuple("http", "dev.localhost", None).unwrap();

    assert!(is_potentially_trustworthy_origin(&https));
    assert!(!is_potentially_trustworthy_origin(&http));
    assert!(is_potentially_trustworthy_origin(&loopback));
    assert!(is_potentially_trustworthy_origin(&sub_localhost));

    let blank = Url::parse("about:blank").unwrap();
    let inherited = DocumentOriginContext::for_navigation(&blank, Some(&https), &mut gen);
    assert!(inherited.inherited && inherited.is_secure_context());
    assert!(inherited.origin.is_same_origin(&https));

    let top_blank = DocumentOriginContext::for_navigation(&blank, None, &mut gen);
    assert!(top_blank.origin.is_opaque() && !top_blank.is_secure_context());

    let f1 = Url::parse("file:///a.html").unwrap();
    let f2 = Url::parse("file:///b.html").unwrap();
    let c1 = DocumentOriginContext::for_navigation(&f1, Some(&https), &mut gen);
    let c2 = DocumentOriginContext::for_navigation(&f2, Some(&https), &mut gen);
    assert!(c1.origin.is_opaque() && !c1.origin.is_same_origin(&c2.origin));

    let mut blobs = BlobUrlRegistry::new(2);
    let b_url = blobs
        .register(https.clone(), "text/plain", b"secret".to_vec())
        .unwrap();
    assert_eq!(blobs.resolve(&b_url, &https).unwrap().data, b"secret");
    assert!(blobs.resolve(&b_url, &http).is_err());
    assert!(blobs.register(http.clone(), "text/plain", vec![]).is_ok());
    assert!(blobs.register(http.clone(), "text/plain", vec![]).is_err());
    assert_eq!(blobs.revoke_for_origin(&https), 1);
    assert!(blobs.resolve(&b_url, &https).is_err());
}

#[test]
fn pna_classifies_ipv4_mapped_ipv6_and_blocks_public_to_local_or_private() {
    let pub_ip = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
    let priv_ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10));
    let meta_ip = IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254));
    let mapped_loop = IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x7f00, 0x0001));
    let mapped_priv = IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x0a00, 0x0001));

    assert_eq!(classify_ip(pub_ip), IpAddressSpace::Public);
    assert_eq!(classify_ip(priv_ip), IpAddressSpace::Private);
    assert_eq!(classify_ip(meta_ip), IpAddressSpace::Private);
    assert_eq!(classify_ip(mapped_loop), IpAddressSpace::Local);
    assert_eq!(classify_ip(mapped_priv), IpAddressSpace::Private);

    let pub_origin = SecurityOrigin::tuple("https", "evil.example", None).unwrap();
    assert_eq!(
        classify_origin_address_space(&pub_origin),
        IpAddressSpace::Public
    );
    assert!(validate_ip_access(
        IpAddressSpace::Public,
        mapped_loop,
        PrivateNetworkPolicy::Enforce
    )
    .is_err());
    assert!(validate_ip_access(
        IpAddressSpace::Public,
        priv_ip,
        PrivateNetworkPolicy::Enforce
    )
    .is_err());
    assert!(validate_ip_access(
        IpAddressSpace::Local,
        mapped_loop,
        PrivateNetworkPolicy::Enforce
    )
    .is_ok());
    assert!(validate_ip_access(
        IpAddressSpace::Public,
        pub_ip,
        PrivateNetworkPolicy::Enforce
    )
    .is_ok());
}

#[test]
fn mixed_content_and_renderer_capabilities() {
    let https = SecurityOrigin::tuple("https", "app.example", None).unwrap();
    let insecure_js = Url::parse("http://cdn.example/a.js").unwrap();
    let local_js = Url::parse("http://127.0.0.1:8080/a.js").unwrap();

    assert!(matches!(
        evaluate_mixed_content(&https, &insecure_js, SubresourceCategory::Script, false),
        MixedContentDecision::Block(_)
    ));
    assert!(matches!(
        evaluate_mixed_content(&https, &insecure_js, SubresourceCategory::Script, true),
        MixedContentDecision::UpgradeToHttps(u) if u.scheme() == "https"
    ));
    assert_eq!(
        evaluate_mixed_content(&https, &local_js, SubresourceCategory::Script, false),
        MixedContentDecision::Allow
    );

    let caps = RendererCapabilities::web_renderer(https);
    assert!(!caps.allow_filesystem && !caps.allow_subprocesses);
    assert!(caps.validate_fetch_capability(&insecure_js).is_ok());
    assert!(caps
        .validate_fetch_capability(&Url::parse("file:///C:/Windows/win.ini").unwrap())
        .is_err());
    assert!(caps
        .validate_fetch_capability(&Url::parse("javascript:alert(1)").unwrap())
        .is_err());
}
