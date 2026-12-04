# API2UI

<p align="center">
  <strong>Turn any JSON API endpoint into a lightweight, borderless desktop & taskbar widget.</strong>
  <img width="297" height="42" alt="image" src="https://github.com/user-attachments/assets/84a4a73c-e43a-4047-8876-11b12cc0003e" />
</p>


<p align="center">
  <a href="#english">English</a> • <a href="#persian">فارسی (Persian)</a>
</p>

---

<a id="english"></a>

## English

**API2UI** is a fast, single-executable Rust desktop widget that polls any `GET` or `POST` JSON API, extracts only the fields you pick, and displays them in a minimal, borderless, fit-content floating window—or pinned directly onto the **Windows 10 / 11 taskbar**.

### Features

* **GET & POST Support:** Query standard `GET` endpoints or send `POST` requests with `application/json`, `application/x-www-form-urlencoded`, or `text/plain` bodies.
* **Built-in Auth & Headers:** Supports **Bearer Token**, **Basic Auth**, **API Key (Header)**, **API Key (Query Param)**, and custom `Key: Value` headers.
* **Interactive JSON Field Picker:** Fetch a live response, search/filter flattened JSON paths (nested objects and arrays like `data.rates[0].price`), add fields with one click, assign custom labels, reorder items, and set per-field refresh intervals. Fields sharing the same request spec are automatically batched into a single HTTP call.
* **Borderless & Fit-Content:** Zero title bar or window buttons (no minimize, maximize, or close). Drag anywhere with the mouse; the widget automatically grows and shrinks to tightly fit its content.
* **Flexible Layouts & Styling:**
  * Display as a **Single Row**, **Single Column**, or **Multi-Row / Column Grid**.
  * Choose **Inline (`Label: Value`)** or **Stacked** labels.
  * Customize RGBA colors (with opacity) for background, border, labels, and values, plus font size, padding, spacing, and corner rounding.
* **Full UTF-8 & Persian/Arabic RTL Support:** Automatically loads system Unicode fonts (with optional custom `.ttf`/`.otf` font support), safely decodes UTF-8 JSON (with BOM stripping), and applies Arabic/Persian letter shaping and Unicode BiDi reordering.
* **Windows 10 & 11 Taskbar Pinning:** Anchor the widget directly onto the taskbar (**Before System Tray**, **Left Edge**, or **Custom X**), fine-tune offsets via sliders or horizontal mouse drag, maintain Z-order automatically, and auto-hide during fullscreen apps or games.
* **System Tray & Persistence:** Access **Settings**, **Refresh Now**, **Always on Top**, **Pin to Taskbar**, and **Exit** from either the system tray icon or by right-clicking the widget. Remembers window position across restarts and includes a one-click **Start with Windows** toggle.

### Build from Source

Requires [Rust](https://www.rust-lang.org/tools/install) (Edition 2021+).

```bash
git clone https://github.com/l3est/API2UI.git
cd API2UI
cargo build --release
```

The standalone executable will be generated at:

```text
target/release/API2UI.exe
```

### Quick Start

1. Run `API2UI.exe`. A compact floating widget appears on screen along with a system tray icon.
2. **Right-click** the widget (or the tray icon) and select **Settings...** (or double-click the tray icon).
3. In **API & Fields**, choose `GET` or `POST`, enter your endpoint URL, configure authentication or request body if needed, and click **Fetch Fields**.
4. Filter the discovered JSON fields and click **Add** next to the values you want to display.
5. Customize each field's **Label** and **Interval (s)**, then adjust layout, colors, custom font, startup, and taskbar docking in the other tabs.

### Configuration File

All settings and saved fields are automatically stored in JSON format:

* **Windows:** `%APPDATA%\API2UI\API2UI\config\config.json`
* **Linux:** `~/.config/api2ui/config.json`
* **macOS:** `~/Library/Application Support/com.API2UI.API2UI/config.json`

### Tech Stack

* **GUI:** `eframe` / `egui`
* **HTTP & JSON:** `reqwest` (rustls), `serde`, `serde_json`
* **Unicode & BiDi:** `unicode-bidi` + built-in Arabic/Persian contextual shaper
* **OS Integration:** `tray-icon`, `directories`, `windows-sys`, `winreg`

---

<a id="persian"></a>

<div dir="rtl">

## فارسی (Persian)

نرم افزار **API2UI** یک ویجت دسکتاپ بسیار سبک، سریع و تک‌فایل (Single Executable) نوشته شده با **Rust** است که اطلاعات را از هر API با خروجی JSON (از نوع `GET` یا `POST`) دریافت می‌کند، فقط فیلدهای مورد نظر شما را جدا می‌کند و در یک پنجره بدون حاشیه و هماهنگ با اندازه محتوا روی دسکتاپ یا مستقیماً روی **تسک‌بار ویندوز ۱۰ و ۱۱** نمایش می‌دهد.

### امکانات

* **پشتیبانی از GET و POST:** امکان ارسال درخواست‌های `GET` و همچنین `POST` با بدنه `application/json`، `application/x-www-form-urlencoded` و `text/plain`.
* **پشتیبانی از روش‌های رایج احراز هویت (Auth) و هدرهای دلخواه:** شامل **Bearer Token**، **Basic Auth**، **API Key در هدر**، **API Key در Query Param** و افزودن هدرهای سفارشی به صورت `Key: Value`.
* **انتخابگر هوشمند فیلدهای JSON:** کافی است آدرس API را وارد کنید تا تمام فیلدهای تودرتو و آرایه‌ها (مانند `data.rates[0].price`) استخراج و لیست شوند. می‌توانید میان آن‌ها جستجو کنید، هر کدام را با یک کلیک اضافه کنید، برچسب (Label) دلخواه بگذارید، ترتیب نمایش را تغییر دهید و برای هر فیلد بازه زمانی بروزرسانی (به ثانیه) تعیین کنید. درخواست‌های مشابه به صورت خودکار در یک درخواست واحد ترکیب می‌شوند.
* **پنجره بدون حاشیه و هماهنگ با محتوا (Fit-Content):** بدون دکمه‌های بستن، کوچک‌کردن یا بزرگ‌کردن. پنجره با ماوس قابل جابه‌جایی است و اندازه آن به صورت خودکار متناسب با محتوای داخلش تغییر می‌کند.
* **چیدمان و ظاهر کاملاً قابل شخصی‌سازی:**
  * نمایش به صورت **تک‌سطری (Single Row)**، **تک‌ستونی (Single Column)** یا **چندسطری / چندستونی (Grid)**.
  * حالت نمایش برچسب به صورت **کنار هم (Inline)** یا **روی هم (Stacked)**.
  * تنظیم رنگ پس‌زمینه (با شفافیت/Opacity)، حاشیه، رنگ برچسب، رنگ مقدار، اندازه فونت، فاصله‌ها و گردی گوشه‌ها.
* **پشتیبانی کامل از UTF-8 و فارسی (RTL):** بارگذاری خودکار فونت‌های یونیکد سیستم، امکان معرفی فونت دلخواه (`.ttf`/`.otf` مثل وزیرمتن)، پردازش ایمن پاسخ‌های UTF-8 و اتصال صحیح حروف و راست‌به‌چپ‌سازی متن‌های فارسی و عربی.
* **پین شدن روی تسک‌بار ویندوز ۱۰ و ۱۱:** امکان قرارگیری مستقیم روی تسک‌بار (سمت چپ سیستم‌تری، لبه چپ یا موقعیت دلخواه)، جابه‌جایی افقی با ماوس یا اسلایدر، حفظ خودکار نمایش روی تسک‌بار و مخفی شدن خودکار هنگام اجرای بازی‌ها و برنامه‌های تمام‌صفحه (Fullscreen).
* **آیکون System Tray و ذخیره تنظیمات:** دسترسی به **Settings**، **Refresh Now**، **Always on Top**، **Pin to Taskbar** و **Exit** از طریق کلیک راست روی پنجره یا آیکون تسک‌بار (Tray). موقعیت پنجره ذخیره می‌شود و گزینه اجرای خودکار با ویندوز (**Start with Windows**) در دسترس است.

### ساخت پروژه از سورس

پیش‌نیاز: نصب بودن [Rust](https://www.rust-lang.org/tools/install)

<div dir="ltr">

```bash
git clone https://github.com/l3est/API2UI.git
cd API2UI
cargo build --release
```

</div>

فایل اجرایی نهایی بدون نیاز به هیچ وابستگی اضافه‌ای در مسیر زیر ساخته می‌شود:

<div dir="ltr">

```text
target/release/API2UI.exe
```

</div>

### راهنمای شروع سریع

1. فایل `API2UI.exe` را اجرا کنید. ویجت روی صفحه ظاهر می‌شود و آیکون آن در System Tray قرار می‌گیرد.
2. روی ویجت (یا آیکون Tray) **کلیک راست** کرده و **Settings...** را انتخاب کنید (یا روی آیکون Tray دابل‌کلیک کنید).
3. در تب **API & Fields**، متد (`GET` یا `POST`) و آدرس API را وارد کنید، در صورت نیاز Auth یا Body را تنظیم کرده و روی **Fetch Fields** بزنید.
4. فیلدهای دلخواه خود را از جدول پیدا کرده و دکمه **Add** را بزنید.
5. برای هر فیلد **Label** (حتی به زبان فارسی) و بازه زمانی بروزرسانی (**Interval**) را مشخص کنید و از تب‌های دیگر، چیدمان، رنگ‌ها، فونت دلخواه، اجرای خودکار و اتصال به تسک‌بار را تنظیم نمایید.

### مسیر ذخیره تنظیمات

تمام فیلدها و تنظیمات به صورت خودکار در فایل زیر ذخیره می‌شوند:

<div dir="ltr">

* **Windows:** `%APPDATA%\API2UI\API2UI\config\config.json`
* **Linux:** `~/.config/api2ui/config.json`
* **macOS:** `~/Library/Application Support/com.API2UI.API2UI/config.json`

</div>

</div>
