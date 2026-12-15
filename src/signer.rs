use crate::Result;
use ring::signature::RsaKeyPair;
use std::path::PathBuf;
const BAD_PASSWORD: &str =
    "The provided key is not a private key, or the provided passphrase is incorrect.";

fn password(
    configured: Option<&str>,
    prompt: &mut dyn FnMut(&'static str) -> std::io::Result<String>,
) -> Result<String> {
    if let Some(pass) = configured {
        return Ok(pass.to_owned());
    }
    prompt("Private key passphrase:").map_err(|_| "Private key passphrase:EOFError: ".into())
}

pub fn load(path: PathBuf, pass: Option<&str>) -> Result<RsaKeyPair> {
    crate::config::warn_permissions(&path);
    let text = zeroize::Zeroizing::new(std::fs::read_to_string(path)?);
    parse(&text, pass)
}

pub fn parse(text: &str, pass: Option<&str>) -> Result<RsaKeyPair> {
    parse_with(text, pass, &mut rpassword::prompt_password)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KeyKind {
    EncryptedPkcs8,
    LegacyEncrypted,
    Plain,
}

fn classify(text: &str) -> KeyKind {
    if text.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----") {
        KeyKind::EncryptedPkcs8
    } else if text.lines().nth(1) == Some("Proc-Type: 4,ENCRYPTED") {
        KeyKind::LegacyEncrypted
    } else {
        KeyKind::Plain
    }
}

fn parse_with(
    text: &str,
    pass: Option<&str>,
    prompt: &mut dyn FnMut(&'static str) -> std::io::Result<String>,
) -> Result<RsaKeyPair> {
    let text = text.trim().trim_end_matches("OCI_API_KEY").trim();
    match classify(text) {
        KeyKind::EncryptedPkcs8 => password(pass, prompt).and_then(|p| {
            roci_oci_core::keys::encrypted_pkcs8(text, &p).map_err(|_| BAD_PASSWORD.into())
        }),
        KeyKind::LegacyEncrypted => password(pass, prompt).and_then(|p| {
            roci_oci_core::keys::legacy_encrypted(text, &p).map_err(|_| BAD_PASSWORD.into())
        }),
        KeyKind::Plain => roci_oci_core::keys::plain(text),
    }
}

pub use roci_oci_core::signing::{sign_request, Request, SigningKey};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompt_when_unconfigured() {
        assert_eq!(
            password(Some("stored"), &mut rpassword::prompt_password).unwrap(),
            "stored"
        );
        assert_eq!(
            password(None, &mut |_| Ok("typed".into())).unwrap(),
            "typed"
        );
        assert!(password(None, &mut |_| Err(std::io::ErrorKind::UnexpectedEof.into())).is_err());
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::*;
    use ring::signature::KeyPair;

    // Disposable synthetic key (password "secret" where encrypted),
    // generated with OpenSSL for these tests only.
    const PLAIN_PKCS8: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCQrDW/6AbS7Onj\n1du2kzjYsHMY5QASxZcKuISSsjFNWx04pVFnigXXegtRLrjnoPGr6iEh4dgWXrMl\n7lqQP7TcxXXtt8SC39i6+/LvQ46Ofh2qYRC/OZC4HYgGWbANGDWwkbL1hyxPPDWK\nU6gHxSpmooRrrZiCRJYh+/0CJa3L/0pNoMMuai6QXvGuhndr70DtFiVI6LWQdbge\nd3eKqlTsOfQ2wxJgC6MUKg3DhXoNBG+h4D2Vr78lCkwgSCr38xfZag98yQaqmpr4\nBv1EUGVs4KCxRZz8Fju50HIxG3ZyJGck/HNNWFeR7I1wLbpspZaBQC4UL6HUw/97\nsIIr+XLPAgMBAAECggEAAvx+PFcRxpc7v+3RYNQ3jC5R2EwbbRSSQmP+RV9Tds4d\nE4CpTLXXDdRn5cxNGZrprvhgqE5jieXfVNBPiXXtlp3Zo7qM9+NrzRBLIRBuVORA\nwILLnoB8GEQKMF3ExvOelOWtCALUsbedQBzrjwPm4cKt13srdr6FStZLKeXIaWzB\nRKLJJ0hEB+P9zjYFTNH3c7fbzCjQWovkiOfNg8JzTbF3VloCA/O+N7j9b3ooxTJX\nu09kaDgy4fAluG1gojwHdZb/TzPXXQLBz09lQnD6bxg+CJ4uWxvFe0M3gJ5OTPFS\nHKHUetdd3NhZCYkrEjWU8Uf3WIAkHB2ltj62NDRE4QKBgQDLCtEkqCl2ISsES0ai\n2xBki6t0zOzj5p3N8q2eJpQPD80mxwKxFToNt8KKUOAJvNAvMpMyeG6XWWpxhSZU\nRrEYIQvKo6BOIUkHGjvYBDEH4ikIUXuH/yXRvf+wORd852IsLjsPOOJM+xrI+RXg\ni3hK4G1zWAZgMG5GUSu+VVgYJQKBgQC2aArtnNgWuHij2YSAnNFV7jAxdwYEMoBv\nF3A5AC0onZqhQ+WNbg//45gKs6tLzILzN00Y0BUenEWJ9Tp3PSr4TGqqA7V7XXfz\ndM3DQarH9Hx9t9uI3COfm2ZC++mI5h5NhJ5cYicvfPe2e9Kz2ODaTRWGas+EqLIH\nJvTcHVDC4wKBgQCTodXYNX2QKyXABYviti4BLZ0JXEeSngh3ytB6gcp9+RtN6r4G\nTEzd1JNbRtrfua4V40wsEm03FwjSaeIovQ3fYYfVW4wfwwv6YhTJSKLt/H+hUL3l\ncJvrGZ9kXt65LvSu8x52PwIsvxgGsTY7Aq4Ao5Zxm7tnDU/hSPvpdNyNEQKBgFUQ\nkkAbi/6UitZGo29jMpCzYtA+pJSihJjKQnCir2yoiys3wb7CHD4GgqpC/dh8iHkq\nSg8PQzoiQJ/EuD5RTU+8O2YMEr90aHMl/qtXXXCgiMoMSxo5J3fQfdExL8jDIFCg\nT0XgFEwmKFN2zV1IABxuJGKqPxqrnVKOjVR1a2tnAoGALvOoDxA8hLPhG2CfcWAj\nJzDk7YrtNcKzvGAz92JtL9Pq91XenLlKzTXIejNG30kBFO5I4A43hPhj4hUpdnqQ\n7HqjdWpHw/t6qSaAuKa06nwWy3GW3gxd8mnlR1sN8YorLqQrHeEfLYTM2J6fZNBa\ns6FpcAqf13O0Dw5Lub02/jg=\n-----END PRIVATE KEY-----\n";
    const PLAIN_PKCS1: &str = "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAkKw1v+gG0uzp49XbtpM42LBzGOUAEsWXCriEkrIxTVsdOKVR\nZ4oF13oLUS6456Dxq+ohIeHYFl6zJe5akD+03MV17bfEgt/Yuvvy70OOjn4dqmEQ\nvzmQuB2IBlmwDRg1sJGy9YcsTzw1ilOoB8UqZqKEa62YgkSWIfv9AiWty/9KTaDD\nLmoukF7xroZ3a+9A7RYlSOi1kHW4Hnd3iqpU7Dn0NsMSYAujFCoNw4V6DQRvoeA9\nla+/JQpMIEgq9/MX2WoPfMkGqpqa+Ab9RFBlbOCgsUWc/BY7udByMRt2ciRnJPxz\nTVhXkeyNcC26bKWWgUAuFC+h1MP/e7CCK/lyzwIDAQABAoIBAAL8fjxXEcaXO7/t\n0WDUN4wuUdhMG20UkkJj/kVfU3bOHROAqUy11w3UZ+XMTRma6a74YKhOY4nl31TQ\nT4l17Zad2aO6jPfja80QSyEQblTkQMCCy56AfBhECjBdxMbznpTlrQgC1LG3nUAc\n648D5uHCrdd7K3a+hUrWSynlyGlswUSiySdIRAfj/c42BUzR93O328wo0FqL5Ijn\nzYPCc02xd1ZaAgPzvje4/W96KMUyV7tPZGg4MuHwJbhtYKI8B3WW/08z110Cwc9P\nZUJw+m8YPgieLlsbxXtDN4CeTkzxUhyh1HrXXdzYWQmJKxI1lPFH91iAJBwdpbY+\ntjQ0ROECgYEAywrRJKgpdiErBEtGotsQZIurdMzs4+adzfKtniaUDw/NJscCsRU6\nDbfCilDgCbzQLzKTMnhul1lqcYUmVEaxGCELyqOgTiFJBxo72AQxB+IpCFF7h/8l\n0b3/sDkXfOdiLC47DzjiTPsayPkV4It4SuBtc1gGYDBuRlErvlVYGCUCgYEAtmgK\n7ZzYFrh4o9mEgJzRVe4wMXcGBDKAbxdwOQAtKJ2aoUPljW4P/+OYCrOrS8yC8zdN\nGNAVHpxFifU6dz0q+ExqqgO1e11383TNw0Gqx/R8fbfbiNwjn5tmQvvpiOYeTYSe\nXGInL3z3tnvSs9jg2k0VhmrPhKiyByb03B1QwuMCgYEAk6HV2DV9kCslwAWL4rYu\nAS2dCVxHkp4Id8rQeoHKffkbTeq+BkxM3dSTW0ba37muFeNMLBJtNxcI0mniKL0N\n32GH1VuMH8ML+mIUyUii7fx/oVC95XCb6xmfZF7euS70rvMedj8CLL8YBrE2OwKu\nAKOWcZu7Zw1P4Uj76XTcjRECgYBVEJJAG4v+lIrWRqNvYzKQs2LQPqSUooSYykJw\noq9sqIsrN8G+whw+BoKqQv3YfIh5KkoPD0M6IkCfxLg+UU1PvDtmDBK/dGhzJf6r\nV11woIjKDEsaOSd30H3RMS/IwyBQoE9F4BRMJihTds1dSAAcbiRiqj8aq51Sjo1U\ndWtrZwKBgC7zqA8QPISz4Rtgn3FgIycw5O2K7TXCs7xgM/dibS/T6vdV3py5Ss01\nyHozRt9JARTuSOAON4T4Y+IVKXZ6kOx6o3VqR8P7eqkmgLimtOp8Fstxlt4MXfJp\n5UdbDfGKKy6kKx3hHy2EzNien2TQWrOhaXAKn9dztA8OS7m9Nv44\n-----END RSA PRIVATE KEY-----\n";
    const ENCRYPTED_PKCS8: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIFLTBXBgkqhkiG9w0BBQ0wSjApBgkqhkiG9w0BBQwwHAQI6XgphPWVapwCAggA\nMAwGCCqGSIb3DQIJBQAwHQYJYIZIAWUDBAEqBBA7A8RZKulG0Nk3GErs8WjCBIIE\n0FWwIATqKxLaN1D/PXdWNsx7I8daGihK+MXDPZQqahERDsZJzFqvmXZ94DdkMJ81\nqZAcmvwurVqa380zNMCgy3cFb52W8Jr92OEj9siJwDYQFOwk5VnrfIQZJazEB67F\nD6o38YQRKaj3NFRZjQiEMNAM/FRa7yfWfhPYBQ/ZouMMRNDyS0hHDrcw76CNfmR3\nn8f/OJhiJEeI6wZ7iDYtNnG7DOkFcD7AbXDaFX6dVAnCgPVzwoe9p4yzH4qXiDkb\no98E73INrIMUkekj8gDtbHucUt60JFaXqDaNL9l+GooWWhKGFSdeBwJWJsiV5wQa\nYFJD2zlKCB69USs8I3xVnt4idfm07+MjlWHmdZtcEVmIVYZVf/g0ZBFeL+qAzslr\n+9ew+TyxEmswZgw37yxiuiwxW5JYCVrVjbMl1ESTyBgGvbD33DChL38sIygSDlsM\nexUZrAb/YUtgS6XDPh0QNwmeD4CewzGxSAYAQKI8Oytlphs32A0Qp9UCC+JfANNx\n6p2/MxQ7+BHzh8T83cui0NMIhX1p+gCO8ZQje5Psu8wFqGPkyV19I0jHVkwewupc\nf5s9XnY0r39E/+UAMi8WOnHEq8Y8MuJVn/N0/kkeY65yZC78Uk19VHj7GkrYN6E1\noboWBXI1fRKOsFxswWK/kO4ZI+rODLSCtoSi6YxXOjlaWHSo2u58X08g/2MJaj91\noo3f+VQw3CFHLKbeXAJstBY6SN7+ZPN9tGt1SYh5jPSNVAxCmx9m/hGZVSU/1Eqx\nPVXWXXsZ6nf3Lj/GX7t6yL9S2Ou/PQKLElA44tKJHABNbOwNfJCCm1DqOayFXif2\nWwhzwRW86Qhmjk5NjiPKlj4Ix2QbOfK3Fkt9gvva+2xloN6kKbyk92jm4HDENDUB\n+ndkbOUriA7tTTGoM+uTMEzzP/LnbXB8zwcbTow4VsDmWgXQdt8dg9e8x8MaZmKE\nxPNZCkcWneNof94GiYpigqQuOrMZHwoVugppka1RTlAOTdJR7g8sec2pQe1NAlF6\n9/qjIg3bWhsKsbag7OguyMk9HlvLDeGn1tab7Xs7yu61ehpOHakiMvc3sXqTF/P2\nyP/GKj3PYCSnjTEr4Nb0ho9ft6wP2OR5sB8KxhSy+H1e+092cd2XknLWQfcZbe8i\n6jG9uVTbeS7cHkTBAQp1Xp+jvKsM/NLmIHPhyE6CPQ/Q3sWN2n0Q26M1yM/79E0M\nv9zGyuDt08ryFscs+mz9xQVS+oFky7AYSYhh3oKgaUQeNbdAFw91KepptZ54m2oX\nSKtUpQBWZB+iV5qY6wqJYR5LIYbQ6gynJqgBCWbpvD2ahpgddDzTtd9Rrm6uSKuR\nKP2ykrta8ODn4srWhTnVq/CHwKZtXx6l4wCFV5w9+EmcvvnyyGmcT2ay5HTDHQhy\n+zEn991PIn1rr390r2mtpLU8+YpMY9uS+bsb/Nx0A3+1PKtShu/0KInevK1RcZED\nBRkk8xw/9a6tcYBn9KQfN4l5sS2JK5dxlcaNrN0+YWY1MMx5cxTP0qWP+vCLKldm\nr2yCuwBJd2ExXYnCWryHhdh5YX7a1qFLUJi1qz0ktgFLS2w7sx+N8diHmTmvrTQv\nQy/mqwBObqpn5mZc/GY2PqBjyu3RR6b8OHeTVoG0MJSY\n-----END ENCRYPTED PRIVATE KEY-----\n";
    const LEGACY: &str = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,DFE440D39D71243F4D3D14ACDA8583A3\n\nViJRp8y6iPkJT6K1pTXAO5Mz38sqB62ar2R6Or91pFXApGPIhK/+eV0ELLbpHm4P\npHv2t6UkxO6IcYweDoywZrz24oMawJrLIj9XmPFv32X/fJSeTq4l0s8+C2wygcUc\nrKWPTPhIna4e0wE0ZPQM7OGz9GEOoNFg7pa2mpBNackO/Aps1P4hQ0ujEwYEk4We\nLNA2GxIit+oT/MPyAJlNn6LqUK41V9An1kYlCLkcWz8xbiru+s9knV6LgLEGRlnV\ncpnzi9mOGAZrr4WzMgp6FVmD3HnIZCzaIXLB0BB2sksoVN31JbYxPbl15KpseEGD\nz0Vc9iJ+F5y9L/TBq9EPp+aSG+g5GRPZ8BX4piuto4W+8qTG+1cfdaVawYIoM92W\n4bh7PcSxDaLZVLxWSrVVuKgJLO1glb9gQr/3787XTHYaa9h36WYTKm8edol2s+TQ\njV/lfIAHOvHxojVWcZID0BLysiWuGkelnCEFSL4YD3CseKli7vgXdsBsZe7PCZM4\nKXNThR4Z6q1OFvfkPd1gU28xDPk0fD5Awa1fjhDa2AbylPzpf0E4Co1tiJdy3xBo\nKZlPBuQbRff0xGVlJ7ElukbbjcpXc9mh/sqPqijnZt/RFADHi8oXxRqKiP8YhmuS\nZemApEPENG696a6GopoH5mLHMgBx2FQdM5E8RUwamFHZCGW0vJC/nvBMU1hGz1fi\nkAmc2h7um+dCO9TFiAnSQEwOxjBBsKftoCUXKzxi/yimV1DGyAm0BcF8966XYsKk\n8/S+FepptOvPhwJnWECv3LEyNYnbX0GWReuXTIYbrLBxlfuNixIiUKLlXjoPQhqC\nadxqiUwHmLOwXhE+RI7SlmQgw4QSuax5xThNC/WuoqcHtvRhW9atc49jL7Nr/jwZ\nDuqBH7aR2naMAEK+5QcWpK2GBiQ2CBJIX8Qa+pbcQ6gDEuqpCYwzH5ZpCw04hWUm\ntP9WWaWbp5oyOaHqPA3Kmd/58UMjLFa7XMvA77hIQ7XUCnDkXEdlMFWcGa8WTaVH\n3PcdzfLLHc6Bc3oWu3znkOFfFn0iB2lsX5+ycay5L+soOBUQBNRwzIvifVOQVi6r\nUyFJzSBNOGqD4HoX6cSabMl4tMQx/pPE4pQPLdvETl4oyqq90kpo4qEJodZH9w67\nQK0jQ7KV8gNLTcWkQkjQRiZKgk4P05LSbpVqjB6xmaSauYAtsxzx5xwjTHLMTgy8\nUi3uD/c2XNZx29GfPkg+4zw0hqdjc57C6XO8ipI/W9ys+S3fpIZxKRLjBkrV7zoi\nJm3f+SQjjAe4LAh95O1B/7anWTmLLUPygUgy+FhXaszZEYLzluahI7/P/nx0rbQL\nTqwgf2aUbg+aH9mZoq0b73+1S44tbRhdfkz0zpiKXEE/UJE01u/3Qq9IF3U3Y2aV\nc5XD3/BMb84pJfkc/ZcBCfpvw0b7wcUGuyUbPMUEG8FtB80gj0r2iXFtzixE9bXu\nLBVITvJcqIX+ko6V65VH0n9/TuJ9BQKwQs/pGmuJtdw7cZVn+m3nkuIYD2VPunNw\nlhvKvNmmZcz8/MICmVrHtzB1lfdHT+EQUrrUqgoaLEKemcKdstwPpxs6tAlmWfuW\n-----END RSA PRIVATE KEY-----\n";

    struct Recorder {
        prompts: Vec<String>,
        answer: std::result::Result<String, std::io::ErrorKind>,
    }

    impl Recorder {
        fn answering(answer: &str) -> Self {
            Self {
                prompts: Vec::new(),
                answer: Ok(answer.into()),
            }
        }
        fn eof() -> Self {
            Self {
                prompts: Vec::new(),
                answer: Err(std::io::ErrorKind::UnexpectedEof),
            }
        }
        fn parse(&mut self, text: &str, pass: Option<&str>) -> Result<RsaKeyPair> {
            let prompts = &mut self.prompts;
            let answer = &self.answer;
            parse_with(text, pass, &mut |prompt| {
                prompts.push(prompt.to_owned());
                answer.clone().map_err(std::io::Error::from)
            })
        }
    }

    fn public_key(key: &RsaKeyPair) -> Vec<u8> {
        key.public_key().as_ref().to_vec()
    }

    #[test]
    fn plain_and_malformed_plain_never_prompt() {
        for text in [PLAIN_PKCS8, PLAIN_PKCS1] {
            let mut recorder = Recorder::eof();
            assert!(recorder.parse(text, None).is_ok());
            assert!(recorder.prompts.is_empty());
        }
        let mut recorder = Recorder::eof();
        assert!(recorder.parse("not a key", None).is_err());
        assert!(recorder.prompts.is_empty());
        // Whitespace and trailing OCI_API_KEY marker still classify plain.
        let marked = format!("  {PLAIN_PKCS8}OCI_API_KEY  ");
        let mut recorder = Recorder::eof();
        assert!(recorder.parse(&marked, None).is_ok());
        assert!(recorder.prompts.is_empty());
    }

    #[test]
    fn encrypted_branches_prompt_exactly_once() {
        let expected = public_key(&parse(PLAIN_PKCS8, None).unwrap());
        for text in [ENCRYPTED_PKCS8, LEGACY] {
            let mut recorder = Recorder::answering("secret");
            let key = recorder.parse(text, None).unwrap();
            assert_eq!(public_key(&key), expected);
            assert_eq!(recorder.prompts, ["Private key passphrase:"]);
        }
    }

    #[test]
    fn configured_passwords_never_prompt_even_when_empty() {
        for text in [ENCRYPTED_PKCS8, LEGACY] {
            let mut recorder = Recorder::eof();
            assert!(recorder.parse(text, Some("secret")).is_ok());
            assert!(recorder.prompts.is_empty());
            // Empty configured value is used as-is, not treated as unset.
            let mut recorder = Recorder::eof();
            let error = recorder.parse(text, Some("")).unwrap_err();
            assert_eq!(error.to_string(), BAD_PASSWORD);
            assert!(recorder.prompts.is_empty());
        }
    }

    #[test]
    fn wrong_password_prompts_once_and_hides_passphrase() {
        for text in [ENCRYPTED_PKCS8, LEGACY] {
            let mut recorder = Recorder::answering("wrong-passphrase");
            let error = recorder.parse(text, None).unwrap_err();
            assert_eq!(error.to_string(), BAD_PASSWORD);
            assert!(!error.to_string().contains("wrong-passphrase"));
            assert_eq!(recorder.prompts.len(), 1);
        }
    }

    #[test]
    fn eof_prompts_once_with_exact_diagnostic() {
        for text in [ENCRYPTED_PKCS8, LEGACY] {
            let mut recorder = Recorder::eof();
            let error = recorder.parse(text, None).unwrap_err();
            assert_eq!(error.to_string(), "Private key passphrase:EOFError: ");
            assert_eq!(recorder.prompts, ["Private key passphrase:"]);
        }
    }

    #[test]
    fn malformed_encrypted_input_still_prompts_first() {
        let mut recorder = Recorder::answering("secret");
        let error = recorder
            .parse("-----BEGIN ENCRYPTED PRIVATE KEY-----\ngarbage", None)
            .unwrap_err();
        assert_eq!(error.to_string(), BAD_PASSWORD);
        assert_eq!(recorder.prompts.len(), 1);

        let mut recorder = Recorder::answering("secret");
        let error = recorder
            .parse(
                "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\ngarbage",
                None,
            )
            .unwrap_err();
        assert_eq!(error.to_string(), BAD_PASSWORD);
        assert_eq!(recorder.prompts.len(), 1);
    }
}
