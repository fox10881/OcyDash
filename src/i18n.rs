//! Editor UI language (English / Arabic) with a small Arabic shaper.
//!
//! egui/epaint has no bidi or complex-text shaping, so Arabic runs are
//! converted to Unicode presentation forms and reordered here before
//! being handed to egui. The LCD renderer uses cosmic-text and does not
//! need any of this.

use std::sync::atomic::{AtomicU8, Ordering};

static LANG: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ar,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ar => "ar",
        }
    }
    pub fn from_code(s: &str) -> Self {
        if s.eq_ignore_ascii_case("ar") {
            Self::Ar
        } else {
            Self::En
        }
    }
}

pub fn set_lang(lang: Lang) {
    LANG.store(
        match lang {
            Lang::En => 0,
            Lang::Ar => 1,
        },
        Ordering::Relaxed,
    );
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 {
        Lang::Ar
    } else {
        Lang::En
    }
}

pub fn is_rtl() -> bool {
    lang() == Lang::Ar
}

/// Translate a static English UI label for the active language.
/// Falls back to the English key. Arabic strings are shaped + reordered
/// for egui's simple LTR-only text rasterizer.
pub fn tr(key: &str) -> String {
    if lang() == Lang::En {
        return key.to_string();
    }
    match arabic(key) {
        Some(a) => shape_rtl(a),
        None => key.to_string(),
    }
}

/// Translate a formatted string when the template has an Arabic entry.
#[allow(dead_code)]
pub fn tr_args(key: &str, args: &[(&str, String)]) -> String {
    if lang() == Lang::En {
        return key.to_string();
    }
    let Some(tpl) = arabic(key) else {
        return key.to_string();
    };
    let mut out = tpl.to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    shape_rtl(&out)
}

fn arabic(key: &str) -> Option<&'static str> {
    Some(match key {
        // Top bar / general
        "OcyDash" => return None,
        "Theme" => "الثيم",
        "Theme name" => "اسم الثيم",
        "Open theme" => "فتح ثيم",
        "No saved themes" => "لا توجد ثيمات محفوظة",
        "Rescan theme folder" => "إعادة فحص مجلد الثيمات",
        "Open themes folder" => "فتح مجلد الثيمات",
        "Save" => "حفظ",
        "New" => "جديد",
        "Gallery" => "المعرض",
        "Undo" => "تراجع",
        "Nothing to undo" => "لا يوجد ما يُتراجع عنه",
        "Undone" => "تم التراجع",
        "Edit theme name" => "تعديل اسم الثيم",
        "Save theme (Ctrl+S)" => "حفظ الثيم (Ctrl+S)",
        "Browse saved themes and originals" => "تصفح الثيمات المحفوظة والأصلية",
        "Unsaved changes" => "تغييرات غير محفوظة",
        "Pack" => "حزمة",
        "Export pack (.ocydash)" => "تصدير حزمة (.ocydash)",
        "Import pack (.ocydash)…" => "استيراد حزمة (.ocydash)…",
        "Usage" => "سجل الاستخدام",
        "Usage history" => "سجل الاستخدام",
        "Settings" => "الإعدادات",
        "Send test frame" => "إرسال إطار تجريبي",
        "Send one test frame to the LCD (service must be running)" => {
            "أرسل إطاراً واحداً للشاشة (يجب أن تكون الخدمة تعمل)"
        }
        "Test frame sent" => "تم إرسال الإطار التجريبي",
        "OcyDash service is not running" => "خدمة OcyDash لا تعمل",
        "Test frame failed" => "فشل إرسال الإطار التجريبي",
        "Language" => "اللغة",
        "English" => "English",
        "Arabic" => "العربية",

        // Dialogs
        "Save changes?" => "حفظ التغييرات؟",
        "Don't save" => "عدم الحفظ",
        "Cancel" => "إلغاء",
        "Delete theme?" => "حذف الثيم؟",
        "Delete theme" => "حذف الثيم",
        "Delete widget" => "حذف العنصر",
        "Delete" => "حذف",
        "Confirm" => "تأكيد",
        "Done" => "تم",
        "Confirm change" => "تأكيد التغيير",
        "Close" => "إغلاق",

        // Left panel
        "Background" => "الخلفية",
        "Color" => "لون",
        "Image / GIF" => "صورة / GIF",
        "Video" => "فيديو",
        "Widgets" => "العناصر",
        "Add widget" => "إضافة عنصر",
        "Add a widget to start editing." => "أضف عنصراً لبدء التعديل.",
        "Rename" => "إعادة تسمية",
        "Move up" => "رفع الطبقة",
        "Move down" => "خفض الطبقة",
        "Snap to grid" => "محاذاة للشبكة",
        "Grid 8 px" => "شبكة 8 بكسل",

        // Inspector
        "Inspector" => "المفتش",
        "Select a widget" => "اختر عنصراً",
        "Choose a widget in the list or on the canvas to edit its properties." => {
            "اختر عنصراً من القائمة أو اللوحة لتعديل خصائصه."
        }
        "Display settings" => "إعدادات العرض",
        "JPEG quality" => "جودة JPEG",
        "Quick controls" => "اختصارات سريعة",
        "Drag widget" => "سحب العنصر",
        "Drag handles" => "مقابض التحجيم",
        "Ctrl + Z" => "Ctrl + Z",
        "Ctrl + S" => "Ctrl + S",
        "Ctrl + D duplicate" => "Ctrl + D تكرار",
        "Arrows nudge" => "الأسهم تحريك دقيق",
        "Ctrl + click multi-select" => "Ctrl + النقر تحديد متعدد",
        "Ctrl + C / V" => "Ctrl + C / V",
        "Visible" => "ظاهر",
        "Position & size" => "الموضع والحجم",
        "Typography" => "الخط",
        "Shadow" => "ظل",
        "Size (px)" => "الحجم (بكسل)",
        "Left" => "يسار",
        "Center" => "وسط",
        "Right" => "يمين",
        "Text color" => "لون النص",
        "Text" => "النص",
        "Label" => "التسمية",
        "Reset" => "إعادة تعيين",
        "Auto-detected name" => "اسم تلقائي",
        "GT clock & date panel" => "لوحة الساعة والتاريخ",
        "Sensor theme" => "ثيم الحساس",
        "Default" => "الافتراضي",
        "Open folder" => "فتح المجلد",
        "Primary" => "اللون الأساسي",
        "Secondary" => "اللون الثانوي",
        "Using default theme" => "تعذّر تحميل الثيم، يُعرض الشكل الافتراضي",
        "Fit text inside box" => "ملاءمة النص داخل الصندوق",
        "Content" => "المحتوى",
        "CPU Temp" => "حرارة المعالج",
        "GPU Temp" => "حرارة كرت الشاشة",
        "CPU Die" => "شريحة المعالج",
        "CPU Load" => "حمل المعالج",
        "GPU Load" => "حمل كرت الشاشة",
        "CPU Power" => "طاقة المعالج",
        "GPU Power" => "طاقة كرت الشاشة",
        "CPU Fan" => "مروحة المعالج",
        "Pump Fan" => "مروحة المضخة",
        "GPU Fan" => "مروحة كرت الشاشة",
        "CPU Name" => "اسم المعالج",
        "GPU Name" => "اسم كرت الشاشة",
        "RAM Total" => "إجمالي الذاكرة",
        "RAM Used" => "الذاكرة المستخدمة",
        "RAM Free" => "الذاكرة الحرة",
        "RAM Load" => "حمل الذاكرة",
        "VRAM Used" => "ذاكرة كرت الشاشة المستخدمة",
        "VRAM Total" => "إجمالي ذاكرة كرت الشاشة",
        "VRAM Load" => "حمل ذاكرة كرت الشاشة",
        "CPU Clock" => "تردد المعالج",
        "GPU Core Clock" => "تردد نواة كرت الشاشة",
        "GPU Memory Clock" => "تردد ذاكرة كرت الشاشة",
        "Clock" => "الساعة",
        "Custom Text" => "نص مخصص",
        "Show unit" => "إظهار الوحدة",
        "Decimals" => "الكسور العشرية",
        "Sensor" => "المستشعر",
        "Auto" => "تلقائي",
        "Progress bar" => "شريط التقدم",
        "Enable bar mode" => "تفعيل وضع الشريط",
        "Line" => "خطي",
        "Ring" => "حلقي",
        "Segments" => "مقسّم",
        "Fill by value" => "تدرج حسب القيمة",
        "Track" => "المسار",
        "Border" => "الحدود",
        "Rounded corners" => "حواف مدورة",
        "Show label" => "إظهار التسمية",
        "Show GB instead of %" => "إظهار GB بدل %",
        "Include total (used / total)" => "إظهار الإجمالي (مستخدم / إجمالي)",
        "Show seconds" => "إظهار الثواني",
        "12-hour clock (AM/PM)" => "ساعة 12 ساعة (AM/PM)",
        "Show history window" => "نافذة السجل الزمني",
        "History metric" => "مقياس السجل",
        "Minutes" => "دقائق",
        "No data yet" => "لا توجد بيانات بعد",
        "History Sparkline" => "مخطط السجل",
        "Min/Max/Avg" => "أدنى/متوسط/أقصى",

        // Canvas
        "Smart pages" => "الصفحات الذكية",
        "Pages" => "الصفحات",
        "Create or configure smart pages" => "إنشاء أو ضبط الصفحات الذكية",
        "Rotation" => "الدوران",
        "Edit layout" => "تحرير التخطيط",
        "Edit conditions" => "تحرير الشروط",

        // Status bar
        "Sensors live" => "المستشعرات متصلة",
        "Waiting for sensors" => "بانتظار المستشعرات",
        "Run on startup" => "تشغيل عند بدء النظام",
        "Startup enabled" => "تم تفعيل التشغيل التلقائي",
        "Startup disabled" => "تم إيقاف التشغيل التلقائي",

        // Smart pages
        "Start with Pulse" => "ابدأ بثيم Pulse",
        "Create Pulse theme" => "إنشاء ثيم Pulse",
        "Use this layout" => "استخدم هذا التخطيط",
        "Create smart copy" => "إنشاء نسخة ذكية",
        "Test rules" => "اختبار القواعد",
        "Conditions" => "الشروط",
        "Priority • first matching page wins" => "الأولوية • أول صفحة مطابقة تفوز",
        "+ Page" => "+ صفحة",
        "Duplicate" => "تكرار",
        "Import" => "استيراد",
        "Export copy" => "تصدير نسخة",
        "Fallback" => "الافتراضي",
        "Show when" => "اعرض عندما",
        "All (AND)" => "الكل (و)",
        "Any (OR)" => "أي (أو)",
        "Make Home" => "اجعله الرئيسية",
        "Delete page" => "حذف الصفحة",
        "Manual only • select a condition to switch automatically." => {
            "يدوي فقط • اختر شرطاً للتبديل التلقائي."
        }
        "+ CPU load" => "+ حمل المعالج",
        "+ GPU load" => "+ حمل كرت الشاشة",
        "Remove condition" => "حذف الشرط",
        "Enter at ≥" => "الدخول عند ≥",
        "Exit at ≤" => "الخروج عند ≤",
        "Suggest exit" => "اقترح الخروج",
        "From hour" => "من الساعة",
        "To hour" => "إلى الساعة",
        "Process contains" => "اسم العملية يحتوي",
        "CPU load" => "حمل المعالج",
        "GPU load" => "حمل كرت الشاشة",
        "CPU avg 60s" => "متوسط المعالج 60 ثانية",
        "Night time" => "وقت الليل",
        "Foreground app" => "التطبيق الأمامي",
        "AC power" => "طاقة AC",
        "Battery" => "البطارية",
        "Unavailable" => "غير متاح",
        "Linked pages" => "صفحات مرتبطة",
        "View layout" => "عرض التخطيط",
        "Reset timers" => "تصفير المؤقتات",
        "Selected" => "المحدد",

        // Usage dialog
        "Last 15 minutes" => "آخر 15 دقيقة",
        "Last hour" => "آخر ساعة",
        "Last 6 hours" => "آخر 6 ساعات",
        "Last 24 hours" => "آخر 24 ساعة",
        "Export CSV" => "تصدير CSV",
        "Refresh" => "تحديث",
        "Min" => "أدنى",
        "Avg" => "متوسط",
        "Max" => "أقصى",
        "No usage log data yet" => "لا توجد بيانات سجل استخدام بعد",
        "CSV exported" => "تم تصدير CSV",
        "Export failed" => "فشل التصدير",

        // Settings dialog
        "Device settings" => "إعدادات الجهاز",
        "Brightness" => "السطوع",
        "Rotation angle" => "زاوية الدوران",
        "Screen off on motion inactivity" => "إطفاء الشاشة عند عدم الحركة",
        "Timeout (s)" => "المهلة (ثانية)",
        "Motion before off-screen" => "الحركة قبل إطفاء الشاشة",
        "Live playback timeout (s)" => "مهلة العرض المباشر (ثانية)",
        "Apply to device" => "تطبيق على الجهاز",
        "Restart device" => "إعادة تشغيل الجهاز",
        "Applied" => "تم التطبيق",
        "Service not running — settings saved, will apply on next connect" => {
            "الخدمة لا تعمل — حُفظت الإعدادات وستُطبق عند الاتصال التالي"
        }
        "Interface language" => "لغة الواجهة",
        "Device" => "الجهاز",

        // Errors / status
        "Could not load theme" => "تعذر تحميل الثيم",
        "Pack exported" => "تم تصدير الحزمة",
        "Pack imported" => "تم استيراد الحزمة",
        "Export pack failed" => "فشل تصدير الحزمة",
        "Import pack failed" => "فشل استيراد الحزمة",
        _ => return None,
    })
}

// ---------- Arabic shaping for egui ----------

#[derive(Clone, Copy)]
struct Letter {
    iso: char,
    fin: char,
    ini: char,
    med: char,
    dual: bool,
    accepts_prev: bool,
}

fn letter(ch: char) -> Option<Letter> {
    // (isolated, final, initial, medial, dual, accepts_prev)
    let f = |iso, fin, ini, med, dual, accepts_prev| {
        Some(Letter {
            iso,
            fin,
            ini,
            med,
            dual,
            accepts_prev,
        })
    };
    match ch {
        '\u{0621}' => Some(Letter { iso: '\u{FE80}', fin: '\u{FE80}', ini: '\u{FE80}', med: '\u{FE80}', dual: false, accepts_prev: false }),
        '\u{0622}' => f('\u{FE81}', '\u{FE82}', '\u{FE81}', '\u{FE82}', false, true),
        '\u{0623}' => f('\u{FE83}', '\u{FE84}', '\u{FE83}', '\u{FE84}', false, true),
        '\u{0624}' => f('\u{FE85}', '\u{FE86}', '\u{FE85}', '\u{FE86}', false, true),
        '\u{0625}' => f('\u{FE87}', '\u{FE88}', '\u{FE87}', '\u{FE88}', false, true),
        '\u{0626}' => f('\u{FE89}', '\u{FE8A}', '\u{FE8B}', '\u{FE8C}', true, true),
        '\u{0627}' => f('\u{FE8D}', '\u{FE8E}', '\u{FE8D}', '\u{FE8E}', false, true),
        '\u{0628}' => f('\u{FE8F}', '\u{FE90}', '\u{FE91}', '\u{FE92}', true, true),
        '\u{0629}' => f('\u{FE93}', '\u{FE94}', '\u{FE93}', '\u{FE94}', false, true),
        '\u{062A}' => f('\u{FE95}', '\u{FE96}', '\u{FE97}', '\u{FE98}', true, true),
        '\u{062B}' => f('\u{FE99}', '\u{FE9A}', '\u{FE9B}', '\u{FE9C}', true, true),
        '\u{062C}' => f('\u{FE9D}', '\u{FE9E}', '\u{FE9F}', '\u{FEA0}', true, true),
        '\u{062D}' => f('\u{FEA1}', '\u{FEA2}', '\u{FEA3}', '\u{FEA4}', true, true),
        '\u{062E}' => f('\u{FEA5}', '\u{FEA6}', '\u{FEA7}', '\u{FEA8}', true, true),
        '\u{062F}' => f('\u{FEA9}', '\u{FEAA}', '\u{FEA9}', '\u{FEAA}', false, true),
        '\u{0630}' => f('\u{FEAB}', '\u{FEAC}', '\u{FEAB}', '\u{FEAC}', false, true),
        '\u{0631}' => f('\u{FEAD}', '\u{FEAE}', '\u{FEAD}', '\u{FEAE}', false, true),
        '\u{0632}' => f('\u{FEAF}', '\u{FEB0}', '\u{FEAF}', '\u{FEB0}', false, true),
        '\u{0633}' => f('\u{FEB1}', '\u{FEB2}', '\u{FEB3}', '\u{FEB4}', true, true),
        '\u{0634}' => f('\u{FEB5}', '\u{FEB6}', '\u{FEB7}', '\u{FEB8}', true, true),
        '\u{0635}' => f('\u{FEB9}', '\u{FEBA}', '\u{FEBB}', '\u{FEBC}', true, true),
        '\u{0636}' => f('\u{FEBD}', '\u{FEBE}', '\u{FEBF}', '\u{FEC0}', true, true),
        '\u{0637}' => f('\u{FEC1}', '\u{FEC2}', '\u{FEC3}', '\u{FEC4}', true, true),
        '\u{0638}' => f('\u{FEC5}', '\u{FEC6}', '\u{FEC7}', '\u{FEC8}', true, true),
        '\u{0639}' => f('\u{FEC9}', '\u{FECA}', '\u{FECB}', '\u{FECC}', true, true),
        '\u{063A}' => f('\u{FECD}', '\u{FECE}', '\u{FECF}', '\u{FED0}', true, true),
        '\u{0641}' => f('\u{FED1}', '\u{FED2}', '\u{FED3}', '\u{FED4}', true, true),
        '\u{0642}' => f('\u{FED5}', '\u{FED6}', '\u{FED7}', '\u{FED8}', true, true),
        '\u{0643}' => f('\u{FED9}', '\u{FEDA}', '\u{FEDB}', '\u{FEDC}', true, true),
        '\u{0644}' => f('\u{FEDD}', '\u{FEDE}', '\u{FEDF}', '\u{FEE0}', true, true),
        '\u{0645}' => f('\u{FEE1}', '\u{FEE2}', '\u{FEE3}', '\u{FEE4}', true, true),
        '\u{0646}' => f('\u{FEE5}', '\u{FEE6}', '\u{FEE7}', '\u{FEE8}', true, true),
        '\u{0647}' => f('\u{FEE9}', '\u{FEEA}', '\u{FEEB}', '\u{FEEC}', true, true),
        '\u{0648}' => f('\u{FEED}', '\u{FEEE}', '\u{FEED}', '\u{FEEE}', false, true),
        '\u{0649}' => f('\u{FEEF}', '\u{FEF0}', '\u{FEEF}', '\u{FEF0}', false, true),
        '\u{064A}' => f('\u{FEF1}', '\u{FEF2}', '\u{FEF3}', '\u{FEF4}', true, true),
        '\u{0671}' => f('\u{FB50}', '\u{FB51}', '\u{FB50}', '\u{FB51}', false, true),
        '\u{067E}' => f('\u{FB56}', '\u{FB57}', '\u{FB58}', '\u{FB59}', true, true),
        '\u{0686}' => f('\u{FB7A}', '\u{FB7B}', '\u{FB7C}', '\u{FB7D}', true, true),
        '\u{0698}' => f('\u{FB8A}', '\u{FB8B}', '\u{FB8C}', '\u{FB8D}', true, true),
        '\u{06A9}' => f('\u{FB8E}', '\u{FB8F}', '\u{FB90}', '\u{FB91}', true, true),
        '\u{06AF}' => f('\u{FB92}', '\u{FB93}', '\u{FB94}', '\u{FB95}', true, true),
        '\u{06CC}' => f('\u{FBFC}', '\u{FBFD}', '\u{FBFE}', '\u{FBFF}', true, true),
        _ => None,
    }
}

fn is_arabic(ch: char) -> bool {
    matches!(ch as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

fn is_diacritic(ch: char) -> bool {
    matches!(ch as u32, 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED)
}

fn lam_alef(ch: char) -> Option<(char, char)> {
    // (isolated ligature, final ligature)
    match ch {
        '\u{0622}' => Some(('\u{FEF5}', '\u{FEF6}')),
        '\u{0623}' => Some(('\u{FEF7}', '\u{FEF8}')),
        '\u{0625}' => Some(('\u{FEF9}', '\u{FEFA}')),
        '\u{0627}' => Some(('\u{FEFB}', '\u{FEFC}')),
        _ => None,
    }
}

/// Shape one RTL run (Arabic text, possibly with Latin tokens already
/// split out) and reverse it for visual order.
fn shape_rtl_run(run: &str) -> String {
    let chars: Vec<char> = run.chars().filter(|c| !is_diacritic(*c)).collect();
    // First pass: shape into logical-order presentation forms.
    let mut shaped: Vec<char> = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        // Lam-alef ligature
        if ch == '\u{0644}' && i + 1 < chars.len() {
            if let Some((iso, fin)) = lam_alef(chars[i + 1]) {
                let prev = i.checked_sub(1).map(|j| chars[j]);
                let connects_prev = prev.is_some_and(|p| {
                    letter(p).is_some_and(|l| l.dual)
                });
                shaped.push(if connects_prev { fin } else { iso });
                i += 2;
                continue;
            }
        }
        let Some(cur) = letter(ch) else {
            // non-Arabic (Latin token or punctuation) — keep as-is
            shaped.push(ch);
            i += 1;
            continue;
        };
        let prev = if i > 0 { chars.get(i - 1).copied() } else { None };
        let next = chars.get(i + 1).copied();
        let connects_prev = cur.accepts_prev && prev.is_some_and(|p| letter(p).is_some_and(|l| l.dual));
        let connects_next = cur.dual && next.is_some_and(|n| letter(n).is_some_and(|l| l.accepts_prev));
        let form = match (connects_prev, connects_next) {
            (true, true) => cur.med,
            (true, false) => cur.fin,
            (false, true) => cur.ini,
            (false, false) => cur.iso,
        };
        shaped.push(form);
        i += 1;
    }
    // Visual order = reversed logical order; mirror bracket pairs.
    shaped
        .iter()
        .rev()
        .map(|c| match c {
            '(' => ')',
            ')' => '(',
            '[' => ']',
            ']' => '[',
            '{' => '}',
            '}' => '{',
            '«' => '»',
            '»' => '«',
            _ => *c,
        })
        .collect()
}

enum Class {
    Rtl,
    Ltr,
    Neutral,
}

fn class(ch: char) -> Class {
    if is_arabic(ch) {
        Class::Rtl
    } else if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '%' | '.' | '/' | ':' | '+' | '-' | '#' | '°') {
        Class::Ltr
    } else {
        Class::Neutral
    }
}

/// Convert a logical-order mixed Arabic/English string into the visual
/// order egui's simple LTR text layout expects.
pub fn shape_rtl(input: &str) -> String {
    if !input.chars().any(is_arabic) {
        return input.to_string();
    }
    // Split into runs; neutral chars attach based on surrounding strong types.
    let chars: Vec<char> = input.chars().collect();
    let kinds: Vec<Class> = chars.iter().map(|c| class(*c)).collect();
    // Resolve neutrals: copy previous strong; leading neutrals copy next strong;
    // neutrals between two strong classes follow previous unless it's a space
    // between RTL and LTR (attach to RTL so words stay together).
    let first_strong = kinds
        .iter()
        .find_map(|k| match k {
            Class::Rtl => Some(true),
            Class::Ltr => Some(false),
            Class::Neutral => None,
        })
        .unwrap_or(true);
    // Build runs in logical order.
    let mut runs: Vec<(bool, String)> = Vec::new(); // (is_rtl, text)
    let mut last_strong = first_strong;
    for (i, &ch) in chars.iter().enumerate() {
        let c = &kinds[i];
        let is_rtl = match c {
            Class::Rtl => {
                last_strong = true;
                true
            }
            Class::Ltr => {
                last_strong = false;
                false
            }
            Class::Neutral => last_strong,
        };
        if let Some((rtl, text)) = runs.last_mut()
            && *rtl == is_rtl
        {
            text.push(ch);
            continue;
        }
        runs.push((is_rtl, ch.to_string()));
    }
    // A neutral-only run between RTL and LTR should follow RTL; already handled.
    // Reverse run order, shape RTL runs.
    let mut out = String::new();
    for (is_rtl, text) in runs.into_iter().rev() {
        if is_rtl {
            out.push_str(&shape_rtl_run(&text));
        } else {
            out.push_str(&text);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_isolated_and_connected_arabic() {
        // سلام: seen-initial, lam+alef final ligature, meem-isolated
        let s = shape_rtl("سلام");
        // Visual order: meem iso, lam-alef final, seen initial
        let v: Vec<char> = s.chars().collect();
        assert_eq!(v, vec!['\u{FEE1}', '\u{FEFC}', '\u{FEB3}']);
        // حفظ: hah-initial, fa-medial, zah-final
        let w: Vec<char> = shape_rtl("حفظ").chars().collect();
        assert_eq!(w, vec!['\u{FEC6}', '\u{FED4}', '\u{FEA3}']);
    }

    #[test]
    fn keeps_latin_tokens_unreversed() {
        let s = shape_rtl("CPU 90%");
        assert_eq!(s, "CPU 90%");
        let mixed = shape_rtl("حفظ OcyDash");
        assert!(mixed.contains("OcyDash"));
    }

    #[test]
    fn language_toggle_translates() {
        set_lang(Lang::Ar);
        assert_ne!(tr("Save"), "Save");
        set_lang(Lang::En);
        assert_eq!(tr("Save"), "Save");
    }
}
