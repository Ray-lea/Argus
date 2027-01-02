//! The guide's sections that tell how to resolve an error the interface shows,
//! and their addresses on the website.
//!
//! Each section is written as the repository path of its heading, in the
//! Chinese guide and in the English one: `pnpm docs:lint` checks every such
//! path in the repository, so a heading renamed or moved fails there. Released
//! versions keep linking to these headings, which therefore keep their names
//! (`docs/AGENTS.md`).

use argus_core::i18n::Locale;

/// A section of the guide that tells how to resolve an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Help {
    /// A protected folder failed the check, for a reason not told.
    Folders,
    FolderWritable,
    FolderOwner,
    FolderLink,
    FolderPermissions,
    /// A file or folder inside a protected folder failed the check.
    FolderItems,
    /// Windows denied the elevated helper access (5).
    AccessDenied,
    StandardAccount,
    TaskRejected,
    AdminRepair,
    OtherOwner,
    ForeignService,
    ServiceStart,
    ServiceDamaged,
    ServiceUpdate,
    SensorDevice,
    SkippedProbe,
    TaskmgrConflict,
    TaskmgrRegistry,
    TaskmgrBusy,
}

impl Help {
    pub const ALL: [Help; 20] = [
        Self::Folders,
        Self::FolderWritable,
        Self::FolderOwner,
        Self::FolderLink,
        Self::FolderPermissions,
        Self::FolderItems,
        Self::AccessDenied,
        Self::StandardAccount,
        Self::TaskRejected,
        Self::AdminRepair,
        Self::OtherOwner,
        Self::ForeignService,
        Self::ServiceStart,
        Self::ServiceDamaged,
        Self::ServiceUpdate,
        Self::SensorDevice,
        Self::SkippedProbe,
        Self::TaskmgrConflict,
        Self::TaskmgrRegistry,
        Self::TaskmgrBusy,
    ];

    /// The name test controls and step files use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Folders => "folders",
            Self::FolderWritable => "folderWritable",
            Self::FolderOwner => "folderOwner",
            Self::FolderLink => "folderLink",
            Self::FolderPermissions => "folderPermissions",
            Self::FolderItems => "folderItems",
            Self::AccessDenied => "accessDenied",
            Self::StandardAccount => "standardAccount",
            Self::TaskRejected => "taskRejected",
            Self::AdminRepair => "adminRepair",
            Self::OtherOwner => "otherOwner",
            Self::ForeignService => "foreignService",
            Self::ServiceStart => "serviceStart",
            Self::ServiceDamaged => "serviceDamaged",
            Self::ServiceUpdate => "serviceUpdate",
            Self::SensorDevice => "sensorDevice",
            Self::SkippedProbe => "skippedProbe",
            Self::TaskmgrConflict => "taskmgrConflict",
            Self::TaskmgrRegistry => "taskmgrRegistry",
            Self::TaskmgrBusy => "taskmgrBusy",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|help| help.name() == name)
    }

    /// The heading in the Chinese guide and in the English one. The Chinese
    /// fragments are heading anchors, not interface text: the catalog check
    /// is told so line by line, and the documentation check that every one
    /// of them still names a heading.
    fn sections(self) -> (&'static str, &'static str) {
        match self {
            Self::Folders => (
                "docs/guide/troubleshooting.md#目录权限", // i18n-ignore
                "docs-en/guide/troubleshooting.md#folder-permissions",
            ),
            Self::FolderWritable => (
                "docs/guide/troubleshooting.md#目录允许其他账户写入", // i18n-ignore
                "docs-en/guide/troubleshooting.md#a-folder-is-writable-by-other-accounts",
            ),
            Self::FolderOwner => (
                "docs/guide/troubleshooting.md#目录的所有者不正确", // i18n-ignore
                "docs-en/guide/troubleshooting.md#the-folder-has-the-wrong-owner",
            ),
            Self::FolderLink => (
                "docs/guide/troubleshooting.md#目录是符号链接或目录联接", // i18n-ignore
                "docs-en/guide/troubleshooting.md#the-folder-is-a-symbolic-link-or-junction",
            ),
            Self::FolderPermissions => (
                "docs/guide/troubleshooting.md#目录缺少有效的权限配置", // i18n-ignore
                "docs-en/guide/troubleshooting.md#the-folder-has-no-valid-permissions",
            ),
            Self::FolderItems => (
                "docs/guide/troubleshooting.md#目录中的文件或子文件夹权限异常", // i18n-ignore
                "docs-en/guide/troubleshooting.md#files-or-subfolders-have-unsafe-permissions",
            ),
            Self::AccessDenied => (
                "docs/guide/troubleshooting.md#拒绝访问", // i18n-ignore
                "docs-en/guide/troubleshooting.md#access-denied",
            ),
            Self::StandardAccount => (
                "docs/guide/troubleshooting.md#当前账户不是管理员", // i18n-ignore
                "docs-en/guide/troubleshooting.md#the-account-is-not-an-administrator",
            ),
            Self::TaskRejected => (
                "docs/guide/troubleshooting.md#无法创建管理员启动任务", // i18n-ignore
                "docs-en/guide/troubleshooting.md#the-administrator-startup-task-cannot-be-created",
            ),
            Self::AdminRepair => (
                "docs/guide/troubleshooting.md#管理员启动需要修复", // i18n-ignore
                "docs-en/guide/troubleshooting.md#administrator-startup-needs-repair",
            ),
            Self::OtherOwner => (
                "docs/guide/troubleshooting.md#服务已授权给另一个账户", // i18n-ignore
                "docs-en/guide/troubleshooting.md#the-service-is-authorized-for-another-account",
            ),
            Self::ForeignService => (
                "docs/guide/troubleshooting.md#同名服务不属于-argus", // i18n-ignore
                "docs-en/guide/troubleshooting.md#a-service-with-the-same-name-is-not-from-argus",
            ),
            Self::ServiceStart => (
                "docs/guide/settings/permissions.md#服务停止或无法启动", // i18n-ignore
                "docs-en/guide/settings/permissions.md#service-stopped-or-unable-to-start",
            ),
            Self::ServiceDamaged => (
                "docs/guide/settings/permissions.md#已损坏的服务", // i18n-ignore
                "docs-en/guide/settings/permissions.md#damaged-service",
            ),
            Self::ServiceUpdate => (
                "docs/guide/settings/permissions.md#服务的启动与更新", // i18n-ignore
                "docs-en/guide/settings/permissions.md#starting-and-updating-the-service",
            ),
            Self::SensorDevice => (
                "docs/guide/settings/kernel-sensors.md#驱动与设备的故障处理", // i18n-ignore
                "docs-en/guide/settings/kernel-sensors.md#troubleshooting-the-driver-and-device",
            ),
            Self::SkippedProbe => (
                "docs/guide/settings/kernel-sensors.md#系统卡死后跳过的硬件探测", // i18n-ignore
                "docs-en/guide/settings/kernel-sensors.md#hardware-probes-skipped-after-a-system-hang",
            ),
            Self::TaskmgrConflict => (
                "docs/guide/settings/task-manager.md#开启替换", // i18n-ignore
                "docs-en/guide/settings/task-manager.md#enabling-replacement",
            ),
            Self::TaskmgrRegistry => (
                "docs/guide/settings/task-manager.md#注册表操作被拒绝", // i18n-ignore
                "docs-en/guide/settings/task-manager.md#registry-operation-denied",
            ),
            Self::TaskmgrBusy => (
                "docs/guide/settings/task-manager.md#程序文件被占用", // i18n-ignore
                "docs-en/guide/settings/task-manager.md#program-file-in-use",
            ),
        }
    }

    /// The section's address on the website: the Chinese guide for Chinese,
    /// the English one for every other language. These are the guide of the
    /// latest release, which the website builds from its tag.
    pub fn url(self, homepage: &str, locale: Locale) -> String {
        let (zh, en) = self.sections();
        let chinese = matches!(locale, Locale::ZhCn | Locale::ZhTw);
        let (section, base) = if chinese {
            (zh, "/docs/")
        } else {
            (en, "/en/docs/")
        };
        let (file, heading) = section
            .split_once('#')
            .expect("a section names its heading");
        let page = file
            .split_once('/')
            .map(|(_, page)| page)
            .expect("a section is in docs/ or docs-en/")
            .trim_end_matches(".md");
        let page = page.strip_suffix("README").unwrap_or(page);
        let page = if page.is_empty() || page.ends_with('/') {
            page.to_owned()
        } else {
            format!("{page}/")
        };
        format!(
            "{}{base}{page}#{}",
            homepage.trim_end_matches('/'),
            fragment(heading)
        )
    }
}

/// A failure as the interface tells it, with the guide's section on resolving
/// it where there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guided {
    pub message: String,
    pub help: Option<Help>,
}

impl Guided {
    pub fn new(message: String, help: Option<Help>) -> Self {
        Self { message, help }
    }
}

impl From<String> for Guided {
    fn from(message: String) -> Self {
        Self {
            message,
            help: None,
        }
    }
}

/// A heading's anchor as a URL fragment: non-ASCII letters percent-encoded,
/// so the address survives every way it is handed to the browser.
fn fragment(anchor: &str) -> String {
    let mut out = String::with_capacity(anchor.len() * 3);
    for byte in anchor.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Help, fragment};
    use argus_core::i18n::Locale;

    const HOME: &str = "https://argustask.com";

    #[test]
    fn every_section_has_a_name_and_both_guides() {
        let mut names = std::collections::HashSet::new();
        for help in Help::ALL {
            assert!(names.insert(help.name()), "{:?}", help);
            assert_eq!(Help::from_name(help.name()), Some(help));
            let (zh, en) = help.sections();
            assert!(zh.starts_with("docs/guide/") && zh.contains(".md#"), "{zh}");
            assert!(
                en.starts_with("docs-en/guide/") && en.contains(".md#"),
                "{en}"
            );
            // The pages are the same in both guides.
            assert_eq!(
                zh.split_once('#').unwrap().0.trim_start_matches("docs/"),
                en.split_once('#').unwrap().0.trim_start_matches("docs-en/")
            );
        }
        assert_eq!(Help::from_name("guide"), None);
    }

    #[test]
    fn chinese_opens_the_chinese_guide_and_the_rest_the_english_one() {
        assert_eq!(
            Help::FolderWritable.url(HOME, Locale::ZhCn),
            format!(
                "{HOME}/docs/guide/troubleshooting/#{}",
                fragment("目录允许其他账户写入")
            )
        );
        assert_eq!(
            Help::FolderWritable.url(HOME, Locale::ZhTw),
            Help::FolderWritable.url(HOME, Locale::ZhCn)
        );
        assert_eq!(
            Help::FolderWritable.url(&format!("{HOME}/"), Locale::JaJp),
            format!("{HOME}/en/docs/guide/troubleshooting/#a-folder-is-writable-by-other-accounts")
        );
        assert_eq!(
            Help::ServiceDamaged.url(HOME, Locale::EnUs),
            format!("{HOME}/en/docs/guide/settings/permissions/#damaged-service")
        );
    }

    #[test]
    fn fragments_are_ascii() {
        assert_eq!(
            fragment("同名服务不属于-argus"),
            "%E5%90%8C%E5%90%8D%E6%9C%8D%E5%8A%A1%E4%B8%8D%E5%B1%9E%E4%BA%8E-argus"
        );
        for help in Help::ALL {
            for locale in [Locale::ZhCn, Locale::EnUs] {
                let url = help.url(HOME, locale);
                assert!(url.is_ascii() && url.starts_with(HOME), "{url}");
                assert_eq!(url.matches('#').count(), 1, "{url}");
            }
        }
    }
}
