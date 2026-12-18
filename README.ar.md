<div dir="rtl" lang="ar">

<!-- Translated from README.md for version 0.1.0. The English text is the reference. -->

<div align="center">

<img src="docs/images/icon.png" width="112" height="112" alt="أيقونة تطبيق تمتمة">

# تمتمة

**إملاء صوتي يكتب العربية كما ينبغي.**

لنظام Windows. اضغط الاختصار مطوّلًا، تكلّم، ثم أفلته: يظهر كلامك في التطبيق
الذي كنت تكتب فيه.

[English](README.md) · **العربية**

[![Version](https://img.shields.io/badge/version-0.1.0-3ddc4a)](CHANGELOG.md)
[![Platform](https://img.shields.io/badge/platform-Windows-47848F)](https://github.com/Ali-Ghazwani/Tamtama/releases/latest)
[![License](https://img.shields.io/badge/license-MIT-3ddc4a)](LICENSE)

### [⬇️ نزّل أحدث إصدار](https://github.com/Ali-Ghazwani/Tamtama/releases/latest)

<img src="docs/images/overview-ar.png" width="820" alt="صفحة «نظرة عامة» في تمتمة">

</div>

## أبرز المزايا

- 🎙️ **اضغط وتكلّم.** يُكتب النص في أي تطبيق، حيث المؤشر.
- ↔️ **العربية والإنجليزية.** اختر إحداهما، أو دع تمتمة تكتشفها.
- ⚡ **الكلمات تظهر أثناء حديثك** مع المزوّدين الفوريين.
- ✨ **تنقيح اختياري.** رتّب النص، أو حوّله إلى تعليمات تقنية أو منظّمة.
- 🤫 **تتوقف عند الصمت.** ومفتاح Escape يلغي.
- 📝 **آخر 20 نتيجة** لتنسخها أو تصحّحها، ويمكنك إيقاف ذلك.
- 🔁 **صحّح الكلمة مرة واحدة** حين يكرر المزوّد خطأها.
- 🎨 **سمة داكنة وفاتحة** وواجهة عربية كاملة.
- 🔒 **خصوصيتك محفوظة.** مفاتيحك أنت. بلا حساب ولا خادم ولا تتبّع.

| السمة الفاتحة | الصوت والذكاء الاصطناعي | المظهر والنظام |
| :-----------: | :---------------------: | :------------: |
| ![صفحة النظرة العامة بالسمة الفاتحة](docs/images/overview-light-ar.png) | ![اختيار مزوّد الكلام ومزوّد النص](docs/images/voice-ar.png) | ![صفحة المظهر والنظام](docs/images/appearance-ar.png) |

## التنزيل

| نظامك | الملف | ملاحظات |
| ----- | ----- | ------- |
| Windows 10 أو 11 | &lrm;`Tamtama_…_x64-setup.exe` | مثبّت، ويضيف WebView2 إن لم يوجد |
| **macOS وLinux** | — | غير مبني وغير مختبَر |

> [!IMPORTANT]
> **المثبّت غير موقَّع رقميًا.** طابِق أولًا بصمة SHA-256 مع المنشورة في صفحة
> الإصدار ([الطريقة](docs/TROUBLESHOOTING.md#check-your-download)).
> ثم إن ظهرت رسالة SmartScreen في Windows، فاختر **More info** ثم **Run anyway**.

## البدء السريع

1. افتح **الصوت والذكاء الاصطناعي**، والصق
   [مفتاح Groq](https://console.groq.com/keys) واضغط **حفظ التغييرات**.
   النماذج معبّأة مسبقًا.
2. انقر حيث تريد النص.
3. اضغط **Win + Alt + Space** مطوّلًا، تكلّم، ثم أفلت.

| المفاتيح | الإجراء |
| -------- | ------- |
| `Win+Alt+Space` | الإملاء (ضغط مطوّل، أو تبديل إن اخترته) |
| `Esc` | إلغاء التسجيل |

وقد يحاسبك المزوّد على استخدامك.

## المزوّدون

| النوع | المزوّدون |
| ----- | --------- |
| فوري (النص أثناء الكلام) | Soniox و Deepgram و OpenAI Realtime و ElevenLabs و AssemblyAI و Speechmatics |
| رفع (النص عند التوقف) | Groq و OpenAI و OpenRouter و Mistral و Cohere Transcribe Arabic وأي خدمة متوافقة مع OpenAI |

جُرّب Groq و Soniox فقط على خدمتيهما الفعلية. البقية مبنية على توثيقهم الرسمي،
وعليها علامة *تجريبي* داخل التطبيق.

> [!NOTE]
> **يبقى الميكروفون مفتوحًا ما دامت تمتمة تعمل ومفتاحك محفوظ**، حتى لا تضيع أول
> كلمة. ويُظهر Windows مؤشر الميكروفون. يُستخدم الصوت أثناء التسجيل فقط، ويذهب
> إلى مزوّد الكلام الذي تختاره فقط، ولا يُحفظ على القرص.

## سياسة توقيع الكود

الإصدارات **غير موقّعة رقميًا بعد**. ننوي التقدّم إلى برنامج
[SignPath Foundation](https://signpath.org/) للمشاريع مفتوحة المصدر.

- المؤلف والمراجع ومعتمد الإصدارات:
  [@Ali-Ghazwani](https://github.com/Ali-Ghazwani).
- الخصوصية: [PRIVACY.md](PRIVACY.md). لا ترسل تمتمة بياناتك إلا إلى المزوّدين
  الذين تضبطهم.

## المزيد

التوثيق بالإنجليزية: [كل المزايا](docs/features.md) · [حل المشاكل](docs/TROUBLESHOOTING.md) · [الخصوصية](PRIVACY.md) · [البناء من المصدر](CONTRIBUTING.md) · [سجل التغييرات](CHANGELOG.md)

## المساهمة

نرحّب ببلاغات الأخطاء عبر [البلاغات](https://github.com/Ali-Ghazwani/Tamtama/issues).
راجع [دليل المساهمة](CONTRIBUTING.md) و[مدونة السلوك](CODE_OF_CONDUCT.md) و[سياسة الأمان](SECURITY.md).

<div align="center">

[رخصة MIT](LICENSE) © 2026 Ali Ghazwani&lrm; · [المكوّنات الخارجية](THIRD-PARTY-NOTICES.md)

</div>

</div>
