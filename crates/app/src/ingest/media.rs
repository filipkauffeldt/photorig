use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Media {
    CfExpress,
    Xqd,
    Sd,
    Card,
    Folder,
}

impl Media {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Media::CfExpress => "CFexpress",
            Media::Xqd => "XQD",
            Media::Sd => "SD",
            Media::Card => "Card",
            Media::Folder => "Folder",
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn media_mounted_at(mount_point: &Path) -> Media {
    let Some(device) = device_mounted_at(mount_point) else {
        return Media::Card;
    };
    let model = reader_model_of(&device).unwrap_or_default();
    media_of_device(&device, &model)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn media_mounted_at(mount_point: &Path) -> Media {
    photorig_ingest::volume_facts_at(mount_point).map_or(Media::Card, |volume| {
        media_of_volume(&volume.file_system, volume.capacity)
    })
}

#[cfg(target_os = "linux")]
pub(super) fn device_mounted_at(mount_point: &Path) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    device_in_mount_table(&mounts, mount_point)
}

#[cfg(any(target_os = "linux", test))]
fn device_in_mount_table(mounts: &str, mount_point: &Path) -> Option<String> {
    mounts.lines().rev().find_map(|line| {
        let mut columns = line.split(' ');
        let device = columns.next()?.strip_prefix("/dev/")?;
        // The kernel writes spaces in mount points as octal escapes.
        let mounted_at = columns.next()?.replace("\\040", " ");
        (Path::new(&mounted_at) == mount_point).then(|| device.to_owned())
    })
}

#[cfg(target_os = "linux")]
fn reader_model_of(device: &str) -> Option<String> {
    let disk = device.trim_end_matches(|character: char| character.is_ascii_digit());
    std::fs::read_to_string(format!("/sys/block/{disk}/device/model")).ok()
}

#[cfg(not(target_os = "linux"))]
const LARGEST_FAT32_SD_CARD_BYTES: u64 = 34_359_738_368;

#[cfg(not(target_os = "linux"))]
fn media_of_volume(file_system: &str, capacity: u64) -> Media {
    let is_fat32 =
        file_system.eq_ignore_ascii_case("fat32") || file_system.eq_ignore_ascii_case("msdos");
    match is_fat32 && capacity <= LARGEST_FAT32_SD_CARD_BYTES {
        true => Media::Sd,
        false => Media::Card,
    }
}

#[cfg(any(target_os = "linux", test))]
fn media_of_device(device: &str, reader_model: &str) -> Media {
    let model = reader_model.to_lowercase();
    let names_sd = model
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| word == "sd" || word == "sdxc" || word == "sdhc");
    if device.starts_with("mmcblk") {
        Media::Sd
    } else if device.starts_with("nvme") || model.contains("cfexpress") {
        Media::CfExpress
    } else if model.contains("xqd") {
        Media::Xqd
    } else if names_sd {
        Media::Sd
    } else {
        Media::Card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_media_from_the_device_or_its_reader() {
        assert_eq!(media_of_device("mmcblk0p1", ""), Media::Sd);
        assert_eq!(media_of_device("nvme1n1p1", ""), Media::CfExpress);
        assert_eq!(media_of_device("sda1", "XQD/CFE Reader"), Media::Xqd);
        assert_eq!(media_of_device("sdb1", "USB3.0 SD Reader"), Media::Sd);
        assert_eq!(media_of_device("sdc1", "Mass Storage"), Media::Card);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn a_small_fat32_volume_is_an_sd_card_and_anything_else_is_just_a_card() {
        assert_eq!(media_of_volume("FAT32", 32_000_000_000), Media::Sd);
        assert_eq!(media_of_volume("FAT32", 128_000_000_000), Media::Card);
        assert_eq!(media_of_volume("exFAT", 64_000_000_000), Media::Card);
        assert_eq!(media_of_volume("NTFS", 16_000_000_000), Media::Card);
        assert_eq!(media_of_volume("", 0), Media::Card);
    }

    #[test]
    fn finds_the_device_behind_a_mount_point_with_spaces() {
        let mounts = "proc /proc proc rw 0 0\n/dev/sdb1 /media/a/NIKON\\040D5 exfat rw 0 0\n";

        let device = device_in_mount_table(mounts, Path::new("/media/a/NIKON D5"));

        assert_eq!(device.as_deref(), Some("sdb1"));
    }
}
