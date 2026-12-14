> Note: Translations may lag behind the English README.

<div align="center">

# MovieBox-TUI

**লোকাল মিডিয়া প্লেয়ার দিয়ে মুভি, টিভি শো এবং লাইভ টিভি খোঁজা, ডাউনলোড ও স্ট্রিম করার টার্মিনাল ইন্টারফেস।**

[English](README.md) | [বাংলা](README_BN.md) | [हिन्दी](README_HI.md) | [Español](README_ES.md)

[![CI](https://img.shields.io/github/actions/workflow/status/mesamirh/MovieBox-Tui/ci.yml?branch=main&label=CI&logo=github&style=flat)](https://github.com/mesamirh/MovieBox-Tui/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/moviebox-tui.svg?logo=rust&style=flat)](https://crates.io/crates/moviebox-tui)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg?style=flat)](#লাইসেন্স-ও-গোপনীয়তা)
[![Telegram](https://img.shields.io/badge/Telegram-Channel-2CA5E0?style=flat&logo=telegram&logoColor=white)](https://t.me/getfromme)
[![Sponsor](https://img.shields.io/badge/Sponsor-Support-EA4AAA?style=flat&logo=githubsponsors&logoColor=white)](docs/sponsors.md)
</div>

[moviebox-tui-walkthrough.webm](https://github.com/user-attachments/assets/7554a7e5-6ff5-49ec-9d87-f821ea99950e)

## মূল সুবিধাসমূহ

- একাধিক নেটিভ প্রোভাইডার এবং কমিউনিটি Stremio অ্যাড-অন থেকে মুভি, টিভি সিরিজ, অ্যানিমে ও এশিয়ান ড্রামা স্ট্রিম করুন।
- চ্যানেল ক্যাটাগরি, সার্চ সহ M3U প্লেলিস্ট ইমপোর্ট করে লাইভ টিভি দেখুন।
- প্লেব্যাকের আগে সরাসরি স্ট্রিম কোয়ালিটি (`4K`, `1080p`, `720p`, `480p`, `Auto`) নির্বাচন করুন।
- কাস্টম অথেনটিকেশন হেডার ও কুকি ফরওয়ার্ডিং সহ সরাসরি `mpv`, `VLC`, বা `IINA`-তে প্লেব্যাক করুন।
- HTTP রেঞ্জ পজ ও রিজুম সাপোর্ট সহ একক পর্ব এবং পুরো সিজনের মাল্টি-সেগমেন্ট ডাউনলোড করুন।
- প্লেব্যাক বা ডাউনলোডের আগে ইন্টারঅ্যাক্টিভ পিকারের মাধ্যমে একাধিক ভাষার সাবটাইটেল ট্র্যাক নির্বাচন করুন।
- Vim নেভিগেশন, মাউস ইন্টারঅ্যাকশন, স্ল্যাশ কমান্ড (`/help`, `/settings`), এবং ১০টি বিল্ট-ইন থিম ব্যবহার করুন।
- স্বয়ংক্রিয় টেক্সট ফলব্যাক সহ নেটিভ Kitty, Sixel এবং iTerm2 পোস্টার রেন্ডারিং।
- কন্টিনিউ-ওয়াচিং টাইমস্ট্যাম্প, ওয়াচ হিস্ট্রি এবং ফেভারিটস সম্পূর্ণ লোকাল ডিস্কে সংরক্ষিত থাকে, কোনো টেলিমেট্রি নেই।

## পূর্বশর্তসমূহ

- মিডিয়া প্লেয়ার: `mpv`, `VLC`, বা `IINA` (macOS) / যেকোনো এক্সটার্নাল ভিডিও প্লেয়ার (Android)।
- পোস্টার: Sixel, Kitty বা iTerm2 সাপোর্টযুক্ত টার্মিনাল (Ghostty, Kitty, WezTerm, iTerm2, foot, Windows Terminal v1.22+)।
- DASH প্লেব্যাক (IINA) ও ডাউনলোড: `yt-dlp` এবং `ffmpeg` (MovieBox DASH ডাউনলোডের জন্য প্রয়োজনীয়, এবং macOS-এ IINA-তে DASH প্লেব্যাকের জন্য `yt-dlp` প্রয়োজনীয়)।

## ইনস্টলেশন
macOS / Linux / Termux:
```bash
curl -fsSL https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.sh | bash
```

Windows (PowerShell):
```powershell
irm https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.ps1 | iex
```

Homebrew, Scoop, Cargo, যাচাইকরণ ও আনইনস্টলসহ সব বিবরণ: [docs/installation.md](docs/installation.md) দেখুন।

## কুইক স্টার্ট

```bash
moviebox-tui
```

- যেকোনো টাইটেল লিখে সার্চ করুন, প্লে করতে `Enter` চাপুন।
- শর্টকাট দেখতে অ্যাপের ভেতর `?` চাপুন, সেটিংসের জন্য `/settings` লিখুন, অথবা ডিরেক্ট ইনস্টল আপডেট করতে `moviebox-tui update` চালান।

## ডকুমেন্টেশন

বিস্তারিত গাইড ও আর্কিটেকচার সম্পর্কে জানতে ভিজিট করুন [**mesamirh.github.io/MovieBox-Tui**](https://mesamirh.github.io/MovieBox-Tui/) অথবা প্রজেক্টের [`docs/`](docs/) ডিরেক্টরি দেখুন:

| গাইড | বিবরণ |
| :--- | :--- |
| [কীবোর্ড ও কন্ট্রোলস](docs/controls.md) | কীবাইন্ডিং, vim নেভিগেশন, সার্চ এবং শর্টকাট |
| [কনফিগারেশন](docs/config.md) | সেটিংস, থিম কাস্টমাইজেশন এবং কনফিগারেশন অপশন |
| [কনটেন্ট প্রোভাইডার](docs/providers.md) | নেটিভ স্ক্র্যাপার (MovieBox, 4KHDHub, Dramachi, BDIX) |
| [Stremio অ্যাড-অন](docs/addons-mode.md) | কমিউনিটি অ্যাড-অন ইনস্টলেশন, ম্যানিফেস্ট URL এবং স্ট্রিম রেজোলিউশন |
| [মিডিয়া প্লেয়ার](docs/players.md) | প্লেয়ার ডিটেকশন, লঞ্চ অপশন ও ফ্ল্যাগ |
| [লাইভ টিভি ও IPTV](docs/tv-mode.md) | M3U প্লেলিস্ট ইমপোর্ট, চ্যানেল সার্চ এবং লাইভ স্ট্রিমিং |
| [ডাউনলোড](docs/downloads.md) | পজ ও রিজুম সাপোর্ট সহ মাল্টি-সেগমেন্ট HTTP রেঞ্জ ডাউনলোড |

## স্পন্সর ও কন্ট্রিবিউশন

- MovieBox-TUI স্পন্সর করতে আগ্রহী? [স্পন্সরশিপের বিকল্প ও শর্তাবলী](docs/sponsors.md) দেখুন।
- পুল রিকোয়েস্ট পাঠানোর আগে [CONTRIBUTING.md](CONTRIBUTING.md) দেখুন, অথবা বাগ রিপোর্ট করতে [GitHub Issues](https://github.com/mesamirh/MovieBox-Tui/issues) ব্যবহার করুন।

## লাইসেন্স ও গোপনীয়তা

[MIT](LICENSE-MIT) অথবা [Apache-2.0](LICENSE-APACHE) লাইসেন্সের অধীনে প্রকাশিত। MovieBox-TUI কোনো টেলিমেট্রি বা ট্র্যাকিং সংগ্রহ করে না; হিস্ট্রি, ফেভারিটস এবং কনফিগারেশন লোকাল ডিস্কে থাকে।

## দাবিত্যাগ (Disclaimer)

এই প্রজেক্টটি কোনো মিডিয়া হোস্ট বা সংরক্ষণ করে না। এটি উন্মুক্ত স্ট্রিম চালানোর একটি স্বাধীন ক্লায়েন্ট; নিজ দেশের আইন মেনে চলার দায়িত্ব ব্যবহারকারীর।
