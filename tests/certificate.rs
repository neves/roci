use rcgen::{CertificateParams, DnType, KeyPair};
use roci::federation::{certificate, identity};

#[test]
fn recognizes_both_tenant_attribute_names() {
    for prefix in ["opc-tenant:", "opc-identity:", "other:"] {
        let mut params = CertificateParams::default();
        params
            .distinguished_name
            .push(DnType::OrganizationalUnitName, format!("{prefix}test"));
        let cert = params.self_signed(&KeyPair::generate().unwrap()).unwrap();
        let data = certificate(&cert.pem()).unwrap();
        let id = identity(&data);
        if prefix == "other:" {
            assert_eq!(
                id.unwrap_err(),
                "The certificate does not contain a tenancy OCID"
            );
        } else {
            let key = id.unwrap();
            let fingerprint = key.strip_prefix("test/fed-x509/").unwrap();
            assert_eq!(fingerprint.split(':').count(), 20);
            assert!(fingerprint
                .split(':')
                .all(|s| s.len() == 2 && s.to_uppercase() == s));
        }
    }
}

#[test]
fn malformed_certificates_are_rejected() {
    assert!(certificate("invalid").is_err());
    assert!(certificate("-----BEGIN CERTIFICATE-----\nAAAA").is_err());
    assert!(identity("!").is_err());
    assert!(identity("AAAA").is_err());
}
