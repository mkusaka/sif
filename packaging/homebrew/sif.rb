class Sif < Formula
  desc "Command-line fuzzy finder, a native Rust port of fzf"
  homepage "https://github.com/mkusaka/sif"
  version "__VERSION__"
  license "MIT"

  on_macos do
    if Hardware::CPU.arm?
      url "__DARWIN_ARM64_URL__"
      sha256 "__DARWIN_ARM64_SHA256__"
    else
      url "__DARWIN_X64_URL__"
      sha256 "__DARWIN_X64_SHA256__"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "__LINUX_ARM64_URL__"
      sha256 "__LINUX_ARM64_SHA256__"
    else
      url "__LINUX_X64_URL__"
      sha256 "__LINUX_X64_SHA256__"
    end
  end

  def install
    bin.install "sif"
    man1.install "sif.1"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/sif --version")
    assert_equal "world", pipe_output("#{bin}/sif -f wld", "hello\nworld").strip
  end
end
