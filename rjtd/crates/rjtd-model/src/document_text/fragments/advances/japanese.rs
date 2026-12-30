//! Print fallbacks for ordinary horizontal Japanese text. These are not
//! decoded font metrics. Font selection still starts with the saved face.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JapaneseFace {
    Mincho,
    Gothic,
    ProportionalGothic,
}

impl DocumentFont {
    pub(crate) fn japanese_face(&self) -> Option<JapaneseFace> {
        // LOGFONT-like charset and pitch/family bytes immediately before
        // the UTF-16BE family name. Restrict this to observed combinations.
        let header = self.raw().get(..30)?;
        if self.source_stream() != "/Font"
            || read_be16_at(header, 0)? != self.id()
            || header[25] != 0x80
            || !matches!(&header[26..29], [3, 2, 1] | [0, 0, 0])
            || self.name().trim().is_empty()
            || self.name().starts_with('@')
        {
            return None;
        }
        match header[29] {
            0x11 => Some(JapaneseFace::Mincho),
            0x31 => Some(JapaneseFace::Gothic),
            // Fixed pitch, no family class. Only an explicit Japanese
            // Gothic name supports a half-em Gothic substitute here.
            0x01 if self.name().contains("ゴシック") => Some(JapaneseFace::Gothic),
            // Pitch alone cannot distinguish a decorative script face
            // from a proportional Gothic. Keep the original substitutes
            // unless the recorded family or the name supports the choice.
            0x02 | 0x32
                if ["ゴシック", "ｺﾞｼｯｸ", "MS PGothic", "POP", "ﾎﾟｯﾌﾟ"]
                    .iter()
                    .any(|s| self.name().contains(s)) =>
            {
                Some(JapaneseFace::ProportionalGothic)
            }
            _ => None,
        }
    }
}

impl JapaneseFace {
    pub(crate) fn push_families(self, names: &mut Vec<String>, name: &str) {
        let fallback: &[&str] = match self {
            Self::Mincho => &["MS Mincho", "Hiragino Mincho ProN", "YuMincho", "Yu Mincho"],
            Self::Gothic => &["MS Gothic", "Hiragino Sans", "Yu Gothic", "Meiryo"],
            Self::ProportionalGothic => &[
                "MS PGothic",
                "MS Gothic",
                "Hiragino Sans",
                "Yu Gothic",
                "Meiryo",
            ],
        };
        names.push(name.to_owned());
        names.extend(
            fallback
                .iter()
                .filter(|&&n| n != name)
                .map(|s| (*s).to_owned()),
        );
    }
}

// Integer units let the frame splitter and the recorded row use the same
// capacity comparison, even when the last glyph exactly fits.
const EM: u32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct JapaneseSpacing {
    proportional: bool,
    gap: i32,
}

impl JapaneseSpacing {
    pub(crate) fn new(face: JapaneseFace, tracking: u16) -> Option<Self> {
        (tracking <= 128).then_some(Self {
            proportional: face == JapaneseFace::ProportionalGothic,
            gap: i32::from(tracking),
        })
    }

    // A locally marked advance belongs to one run, independent of
    // justification. Require the accompanying flag in the style reader.
    pub(crate) fn marked(tracking: u16) -> Option<Self> {
        (tracking <= EM as u16).then_some(Self {
            proportional: false,
            gap: i32::from(tracking),
        })
    }

    pub(crate) fn proportional(self) -> bool {
        self.proportional
    }

    pub(crate) fn supports(text: &str) -> bool {
        !text.is_empty() && text.chars().all(|c| {
            !is_text_continuation(c) && !c.is_control()
                && matches!(c as u32, 0x20..=0x7e | 0x2010..=0x2027 | 0x2030..=0x205e | 0x2100..=0x27ff | 0x3000..=0x30ff | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xff9d)
        })
    }

    pub(crate) fn half_cells(c: char) -> u32 {
        if c.is_ascii() || ('\u{ff61}'..='\u{ff9d}').contains(&c) {
            1
        } else {
            2
        }
    }

    fn units(self, c: char) -> u32 {
        let half = Self::half_cells(c) == 1;
        let base = if self.proportional {
            proportional_em32(c) * 32
        } else if half {
            EM / 2
        } else {
            EM
        };
        base.saturating_add_signed(if half {
            self.gap.div_euclid(2)
        } else {
            self.gap
        })
    }

    pub(crate) fn step(self, c: char, em: f32) -> f32 {
        self.units(c) as f32 * em / EM as f32
    }

    fn total(self, text: &str) -> u64 {
        text.chars().map(|c| u64::from(self.units(c))).sum()
    }

    pub(crate) fn width(self, text: &str, em: f32) -> f32 {
        self.total(text) as f32 * em / EM as f32
    }

    pub(crate) fn width_mm100(self, text: &str, em: u16) -> Option<u32> {
        let scaled = self.total(text).checked_mul(u64::from(em))?;
        u32::try_from((scaled + u64::from(EM / 2)) / u64::from(EM)).ok()
    }

    pub(crate) fn positions(self, text: &str, em: f32) -> Vec<f64> {
        let mut at = 0u64;
        std::iter::once(0.)
            .chain(text.chars().map(|c| {
                at += u64::from(self.units(c));
                at as f64 * f64::from(em) / f64::from(EM)
            }))
            .collect()
    }

    pub(crate) fn origins(self, text: &str, x: f32, em: f32) -> String {
        let p = self.positions(text, em);
        p[..p.len() - 1]
            .iter()
            .map(|v| format!("{:.3}", f64::from(x) + v))
            .collect::<Vec<_>>()
            .join(" ")
    }

    // Do not expand a short final line, or squeeze a long line so far
    // that the narrowest punctuation loses its advance.
    pub(crate) fn fitted(self, text: &str, width: u32, em: u32, continued: bool) -> Option<Self> {
        if !Self::supports(text) || em == 0 {
            return None;
        }
        let target = i64::from(width) * i64::from(EM) / i64::from(em);
        let nominal = Self { gap: 0, ..self };
        let mut used = 0i64;
        let mut weight = 0i64;
        for c in text.chars() {
            used += i64::from(nominal.units(c));
            weight += i64::from(Self::half_cells(c));
        }
        // Round down at both resolutions. Half cells must also fit when
        // the gap is negative and not divisible by two.
        let gap = ((target - used) * 2).div_euclid(weight);
        let delta = gap - i64::from(self.gap);
        if delta > 0 && (!continued || gap > 128) {
            return Some(self);
        }
        if delta < -128 {
            return None;
        }
        Some(Self {
            gap: gap as i32,
            ..self
        })
    }
}

// Width classes estimated in 1/32 em from advances on ordinary Japanese
// print lines. Keep unclassified ideographs full width. Latin and kana
// shapes vary by installed substitute, so this remains a paint estimate.
fn proportional_em32(c: char) -> u32 {
    match c {
        ' ' => 10,
        'i' | 'l' | 'I' | '.' | ',' | ':' | '!' => 9,
        'm' | 'w' | 'M' | 'W' => 25,
        'A'..='Z' => 21,
        '!'..='~' | '\u{ff61}'..='\u{ff9d}' => 16,
        '：' | '「' | '」' | '『' | '』' | '（' | '）' | '［' | '］' | '【' | '】' => 16,
        '、' | '。' | '・' | '，' | '．' | 'く' | 'ィ' | 'ト' => 21,
        '０'..='９' => 22,
        'う' | 'ド' | 'ッ' | 'ょ' => 23,
        'り' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ァ' | 'ゥ' | 'ェ' | 'ォ'
        | 'ャ' | 'ュ' | 'ョ' => 24,
        'さ' | 'し' | 'じ' | 'と' => 25,
        'っ' | 'こ' | 'ぐ' | 'ら' | 'も' | 'イ' | 'ク' => 26,
        'き' | 'を' | 'レ' => 27,
        'ち' | 'ど' | 'よ' | 'る' | 'テ' | 'ビ' | 'ン' => 28,
        'え' | 'ぎ' | 'て' | 'で' | 'な' | 'ま' | 'ア' | 'ゴ' | 'シ' | 'ス' | 'チ' | 'ニ'
        | 'マ' => 29,
        'す' | 'ぞ' | 'び' | 'む' | 'め' | 'ん' | 'ー' => 31,
        'か' | 'が' | 'せ' | 'ぜ' | 'の' | 'は' | 'ば' | 'み' | 'や' | 'れ' | 'わ' | 'ル' => {
            32
        }
        'ぁ'..='ゖ' | 'ァ'..='ヺ' => 30,
        _ => 32,
    }
}

impl JapaneseSpacing {
    /// Long wrapped lines permit a small accumulated rounding error, never
    /// more than 1/8 em. The caller must still fit the returned run into the
    /// actual opening. Do not apply these breaks to saved physical rows.
    pub(crate) fn split(self, text: &str, width: u32, em: u32) -> Option<(&str, &str)> {
        if text.is_empty() || em == 0 {
            return None;
        }
        let limit = u64::from(width) * u64::from(EM) / u64::from(em);
        let mut at = 0;
        let mut legal = 0;
        let mut previous = None;
        for (i, c) in text.char_indices() {
            if i > 0 && previous.is_some_and(|prev| can_break(prev, c)) {
                legal = i;
            }
            at += u64::from(self.units(c));
            if at > limit + (limit / 128).min(128) {
                let cut = if legal > 0 { legal } else { i };
                return (cut > 0).then(|| text.split_at(cut));
            }
            previous = Some(c);
        }
        Some((text, ""))
    }
}

// A bounded subset of JLREQ line-start and line-end prohibitions. Retain
// ASCII words when they fit and use the last fitting scalar for a long token.
fn can_break(left: char, right: char) -> bool {
    !("（〔［｛〈《「『【‘“(".contains(left)
        || "、。，．・：；？！ー々）〕］｝〉》」』】’”ぁぃぅぇぉっゃゅょァィゥェォッャュョヵヶ,.:;!?)".contains(right)
        || is_text_continuation(right)
        || left.is_ascii_alphanumeric() && right.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(name: &str, pitch: u8) -> DocumentFont {
        let mut raw = vec![0; 30];
        raw[1] = 7;
        raw[25] = 0x80;
        raw[29] = pitch;
        DocumentFont::new("/Font", 7, 0, name, raw)
    }

    #[test]
    fn prefer_the_recorded_japanese_face_only_for_unique_horizontal_records() {
        let gothic = face("ＭＳ Ｐゴシック", 0x32);
        let selected = gothic.japanese_face().unwrap();
        assert_eq!(selected, JapaneseFace::ProportionalGothic);
        let mut names = Vec::new();
        selected.push_families(&mut names, gothic.name());
        assert_eq!(names[..2], ["ＭＳ Ｐゴシック", "MS PGothic"]);
        assert_eq!(
            face("明朝", 0x11).japanese_face(),
            Some(JapaneseFace::Mincho)
        );
        assert_eq!(
            face("ゴシック", 0x31).japanese_face(),
            Some(JapaneseFace::Gothic)
        );
        assert_eq!(
            face("特太ゴシック体", 0x01).japanese_face(),
            Some(JapaneseFace::Gothic)
        );
        assert!(face("装飾", 0x01).japanese_face().is_none());
        assert!(face("装飾", 0x02).japanese_face().is_none());
        assert!(
            face("Malgun Gothic Semilight", 0x32)
                .japanese_face()
                .is_none()
        );
        assert_eq!(
            crate::font_family_aliases("Malgun Gothic Semilight")[..2],
            ["Malgun Gothic", "Apple SD Gothic Neo"]
        );
        assert!(face("@ＭＳ ゴシック", 0x31).japanese_face().is_none());
        assert!(
            DocumentFont::new("/Font", 2, 0, "明朝", gothic.raw().to_vec())
                .japanese_face()
                .is_none()
        );
        assert!(
            DocumentFont::new("/Font", 7, 0, "明朝", vec![0; 29])
                .japanese_face()
                .is_none()
        );
        let mut doc = Document::from_plain_text("");
        doc.push_font(gothic);
        assert_eq!(doc.source_font(7).unwrap().name(), "ＭＳ Ｐゴシック");
        doc.push_font(face("明朝", 0x11));
        assert!(doc.source_font(7).is_none());
    }

    #[test]
    fn japanese_ink_origins_and_carets_use_the_same_full_and_half_cells() {
        let fixed = JapaneseSpacing::new(JapaneseFace::Mincho, 0).unwrap();
        let text = "ＡAｶ文";
        assert_eq!(fixed.positions(text, 16.), [0., 16., 24., 32., 48.]);
        assert_eq!(fixed.origins(text, 4., 16.), "4.000 20.000 28.000 36.000");
        assert_eq!(fixed.width_mm100(text, 370), Some(1110));
        assert_eq!(fixed.split(text, 740, 370), Some(("ＡAｶ", "文")));
        let prop = JapaneseSpacing::new(JapaneseFace::ProportionalGothic, 0).unwrap();
        assert!(prop.width("iiii", 16.) < prop.width("WWWW", 16.));
        assert!(prop.width("「こ」", 16.) < fixed.width("「こ」", 16.));
        for unsupported in ["", "A\tB", "か\u{3099}", "a\u{200b}b", "文\u{fe00}"] {
            assert!(!JapaneseSpacing::supports(unsupported));
        }
    }

    #[test]
    fn fitting_bounds_preserve_short_last_lines_and_reject_overfull_runs() {
        let fixed = JapaneseSpacing::new(JapaneseFace::Gothic, 0).unwrap();
        assert_eq!(fixed.fitted("甲乙", 2150, 1000, false), Some(fixed));
        let justified = fixed.fitted("甲乙", 2150, 1000, true).unwrap();
        assert!(justified.width("甲乙", 1000.) > 2148.);
        assert_eq!(fixed.fitted("甲乙", 4000, 1000, true), Some(fixed));
        assert!(fixed.fitted("甲乙", 900, 1000, true).is_none());
        assert!(JapaneseSpacing::new(JapaneseFace::Gothic, 129).is_none());
        let t = "甲a乙a";
        let fitted = fixed.fitted(t, 2911, 1000, false).unwrap();
        let p = fitted.positions(t, 1000.);
        assert!(p.windows(2).all(|w| w[0] < w[1]));
        assert!(p.last().unwrap() <= &2911.);
        assert_eq!(*p.last().unwrap(), f64::from(fitted.width(t, 1000.)));
    }

    #[test]
    fn frame_breaks_keep_punctuation_and_fitting_words_together() {
        let s = JapaneseSpacing::new(JapaneseFace::Mincho, 0).unwrap();
        for (text, a, b) in [
            ("甲乙。", "甲", "乙。"),
            ("甲「乙", "甲", "「乙"),
            ("甲ABC", "甲", "ABC"),
            ("ABCDE", "ABCD", "E"),
            ("甲乙丙", "甲乙", "丙"),
        ] {
            assert_eq!(s.split(text, 2000, 1000), Some((a, b)));
        }
        assert!(s.split("甲", 100, 1000).is_none());
        assert!(s.split("甲", 100, 0).is_none());
    }
}
