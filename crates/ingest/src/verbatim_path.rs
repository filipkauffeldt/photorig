const SHORTEST_PATH_NEEDING_VERBATIM_PREFIX: usize = 248;
const BACKSLASH: u16 = b'\\' as u16;
const QUESTION_MARK: u16 = b'?' as u16;
const DOT: u16 = b'.' as u16;

pub(crate) fn with_verbatim_prefix_when_long(path: &[u16]) -> Vec<u16> {
    match path.len() >= SHORTEST_PATH_NEEDING_VERBATIM_PREFIX {
        true => with_verbatim_prefix(path),
        false => path.to_vec(),
    }
}

fn with_verbatim_prefix(path: &[u16]) -> Vec<u16> {
    match path {
        [BACKSLASH, BACKSLASH, QUESTION_MARK | DOT, BACKSLASH, ..] => path.to_vec(),
        [BACKSLASH, BACKSLASH, server_and_share @ ..] => {
            [&utf16(r"\\?\UNC\"), server_and_share].concat()
        }
        [_drive, colon, BACKSLASH, ..] if *colon == u16::from(b':') => {
            [&utf16(r"\\?\"), path].concat()
        }
        _ => path.to_vec(),
    }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(prefix: &str) -> String {
        format!(
            "{prefix}{}",
            "a".repeat(SHORTEST_PATH_NEEDING_VERBATIM_PREFIX)
        )
    }

    fn prefixed(path: &str) -> String {
        String::from_utf16(&with_verbatim_prefix_when_long(&utf16(path))).unwrap()
    }

    #[test]
    fn a_short_path_is_left_as_it_is() {
        assert_eq!(prefixed(r"C:\photos\shot.NEF"), r"C:\photos\shot.NEF");
    }

    #[test]
    fn a_long_drive_path_gets_the_verbatim_prefix() {
        let path = long(r"C:\photos\");

        assert_eq!(prefixed(&path), format!(r"\\?\{path}"));
    }

    #[test]
    fn a_long_network_path_gets_the_verbatim_unc_prefix() {
        let path = long(r"\\server\share\");

        assert_eq!(prefixed(&path), format!(r"\\?\UNC\{}", &path[2..]));
    }

    #[test]
    fn a_long_path_that_is_already_verbatim_or_a_device_path_is_left_as_it_is() {
        for path in [long(r"\\?\C:\photos\"), long(r"\\.\pipe\")] {
            assert_eq!(prefixed(&path), path);
        }
    }
}
