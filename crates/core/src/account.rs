//! Compatibility with tag-based contacts and profiles with an independent flag.
//! No dates are synthesized when an old import has no recorded mark.
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;

pub const LOW_QUALITY_TAG: &str = "降智";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    TaggedContact,
    SeparateFlag,
}

impl Format {
    pub fn tags(self, raw: &[String]) -> Result<Vec<String>> {
        let mut tags = Vec::new();
        let mut seen = HashSet::new();
        for value in raw {
            let tag = value.trim();
            let split = self == Self::SeparateFlag;
            if tag.is_empty() || (split && tag == LOW_QUALITY_TAG) {
                continue;
            }
            if !seen.insert(if split {
                tag.to_lowercase()
            } else {
                tag.to_owned()
            }) {
                continue;
            }
            if split {
                ensure!(
                    tag.chars().count() <= 48 && !tag.chars().any(char::is_control),
                    "标签最多 48 个字符，不得包含控制字符"
                );
                ensure!(tags.len() < 32, "每个实例最多 32 个标签");
            }
            tags.push(tag.to_owned());
        }
        Ok(tags)
    }

    pub fn email(self, raw: &str) -> Result<String> {
        let tagged = self == Self::TaggedContact;
        let email = if tagged {
            raw.trim().to_owned()
        } else {
            raw.trim().to_lowercase()
        };
        let invalid = if tagged {
            "请只输入账号邮箱，不要输入密码或验证码"
        } else {
            "请输入有效的邮箱地址，每行一个，最多 64 个字符。请勿包含密码或验证码。"
        };
        let (local, domain) = email.split_once('@').context(if tagged {
            "请输入有效的账号邮箱"
        } else {
            invalid
        })?;
        ensure!(
            !local.is_empty() && !email.contains("----") && domain.contains('.'),
            invalid
        );
        if tagged {
            ensure!(
                !domain.starts_with('.')
                    && !domain.ends_with('.')
                    && email.len() <= 254
                    && !domain.contains('@')
                    && !email.chars().any(|c| c.is_whitespace() || c.is_control()),
                invalid
            );
        } else {
            ensure!(
                email.chars().count() <= 64
                    && !local.starts_with('.')
                    && !local.ends_with('.')
                    && !local.contains("..")
                    && local
                        .chars()
                        .all(|c| c.is_alphanumeric() || ".!#$%&'*+/=?^_~{}|-".contains(c))
                    && domain.split('.').all(|part| !part.is_empty()
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && part.chars().all(|c| c.is_alphanumeric() || c == '-')),
                invalid
            );
        }
        Ok(email)
    }

    pub fn mark_time(self, previous: bool, flagged: bool, explicit: bool) -> MarkTime {
        if previous == flagged && !explicit {
            MarkTime::Keep
        } else if self == Self::TaggedContact && !flagged {
            MarkTime::Clear
        } else {
            MarkTime::Stamp
        }
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum MarkTime {
    Keep,
    Stamp,
    Clear,
}

pub fn flagged(tags: &[String]) -> bool {
    tags.iter().any(|tag| tag == LOW_QUALITY_TAG)
}

#[cfg(test)]
mod tests {
    use super::{Format::*, MarkTime::*, *};

    #[test]
    fn profile_formats_keep_distinct_tag_and_date_semantics() -> Result<()> {
        let raw = [" A ", "A", "a", "降智", " "].map(String::from);
        assert!(flagged(&raw));
        assert_eq!(TaggedContact.tags(&raw)?, ["A", "a", "降智"]);
        assert_eq!(SeparateFlag.tags(&raw)?, ["A"]);
        for format in [TaggedContact, SeparateFlag] {
            assert_eq!(format.mark_time(true, true, false), Keep);
            assert_eq!(format.mark_time(false, true, false), Stamp);
        }
        assert_eq!(TaggedContact.mark_time(true, false, false), Clear);
        assert_eq!(SeparateFlag.mark_time(true, false, false), Stamp);
        assert_eq!(SeparateFlag.mark_time(false, false, true), Stamp);
        Ok(())
    }

    #[test]
    fn legacy_contact_spelling_and_strict_normalization() -> Result<()> {
        let original = " A+tag@EXAMPLE.invalid ";
        assert_eq!(TaggedContact.email(original)?, original.trim());
        assert_eq!(SeparateFlag.email(original)?, "a+tag@example.invalid");
        for format in [TaggedContact, SeparateFlag] {
            for bad in ["x@y", "a@b.c----password", "x@@y.invalid", "a b@c.invalid"] {
                assert!(format.email(bad).is_err());
            }
        }
        assert!(SeparateFlag.email("a..b@c.invalid").is_err());
        assert!(TaggedContact.email("a..b@c.invalid").is_ok());
        Ok(())
    }
}
