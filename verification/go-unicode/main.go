// Generate deterministic fingerprints of Go's simple Unicode tables for the
// Rust differential tests. No fzf checkout or third-party modules are needed.
package main

import (
	"fmt"
	"unicode"
	"unicode/utf8"
)

func category(r rune) uint32 {
	switch {
	case unicode.IsLower(r):
		return 1
	case unicode.IsUpper(r):
		return 2
	case unicode.IsNumber(r):
		return 3
	case unicode.IsLetter(r):
		return 4
	default:
		return 0
	}
}

func main() {
	if unicode.Version != "15.0.0" {
		panic("use a Go installation with Unicode 15.0.0 tables")
	}
	lower, upper, class := uint64(0xcbf29ce484222325), uint64(0xcbf29ce484222325), uint64(0xcbf29ce484222325)
	for r := rune(0); r <= utf8.MaxRune; r++ {
		if !utf8.ValidRune(r) {
			continue
		}
		// FNV-style multiply/xor over scalar values, not UTF-8 bytes.
		lower = (lower ^ uint64(unicode.ToLower(r))) * 0x100000001b3
		upper = (upper ^ uint64(unicode.ToUpper(r))) * 0x100000001b3
		class = (class ^ uint64(category(r))) * 0x100000001b3
	}
	fmt.Printf("lower: %016x\nupper: %016x\ncategory: %016x\n", lower, upper, class)
}
