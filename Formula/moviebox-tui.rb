class MovieboxTui < Formula
  VERSION = "0.1.32"
  MACOS_ARM64_SHA256 = "05b47dcb93cb91ff0b8be9e231a1fc1c21982b527176a3dc154af4769073d34b"
  MACOS_X64_SHA256 = "2530c4f6ab48f31aba16d6b1ed710b3210a1a06b1ad06d218419c1931c3181ef"
  LINUX_X64_SHA256 = "28a2cfca3a8c11b5c742cde2c4d4f18ef41747445d1f5c1c89f61bb0572d7ee9"
  LINUX_ARM64_SHA256 = "81c56d3129aef2f607945d007e53049117704db29fb9f49c3b39d2010b1e5000"
  LINUX_ARMV7_SHA256 = "4e88179b5b181fa6c7eb52e5e13aa8a15bbd1f42a73358aeadbf18b2458a2811"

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
