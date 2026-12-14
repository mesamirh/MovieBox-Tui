class MovieboxTui < Formula
  VERSION = "0.1.31"
  MACOS_ARM64_SHA256 = "4888ffd627d0ceeb5fdcee5deedf97205bfce72558c6b1f0097fde9478934b10"
  MACOS_X64_SHA256 = "3731644749c170ae6eb918c95cbc67fe4e625d7b7be8bd9737701c204ae458a7"
  LINUX_X64_SHA256 = "0dc978df80be7447494df3080b58ac2f47f016d837d60b7bd61d42c6f67c8ee0"
  LINUX_ARM64_SHA256 = "6385821b8bf6d822052312fe46007cb4d0563ecad370b8b4d12e10973c3797c8"
  LINUX_ARMV7_SHA256 = "27ccb1788ecece397aaccf9e234b1e2a1ea2aeea055c056b7d27a3fbd5b429e8"

  desc "Stream movies, shows, anime, and live TV from your terminal"
  homepage "https://github.com/mesamirh/MovieBox-Tui"
  version VERSION
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/mesamirh/MovieBox-Tui/releases/download/v#{VERSION}/MovieBox_macOS_arm64.tar.gz"
      sha256 MACOS_ARM64_SHA256
    else
      url "https://github.com/mesamirh/MovieBox-Tui/releases/download/v#{VERSION}/MovieBox_macOS_x64.tar.gz"
      sha256 MACOS_X64_SHA256
    end
  end

  on_linux do
    if Hardware::CPU.arm? && Hardware::CPU.is_64_bit?
      url "https://github.com/mesamirh/MovieBox-Tui/releases/download/v#{VERSION}/MovieBox_Linux_arm64.tar.gz"
      sha256 LINUX_ARM64_SHA256
    elsif Hardware::CPU.arm?
      url "https://github.com/mesamirh/MovieBox-Tui/releases/download/v#{VERSION}/MovieBox_Linux_armv7.tar.gz"
      sha256 LINUX_ARMV7_SHA256
    else
      url "https://github.com/mesamirh/MovieBox-Tui/releases/download/v#{VERSION}/MovieBox_Linux_x64.tar.gz"
      sha256 LINUX_X64_SHA256
    end
  end

  def install
    bin.install "moviebox-tui"
  end

  test do
    system "#{bin}/moviebox-tui", "--version"
  end
end
