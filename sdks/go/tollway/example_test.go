package tollway_test

import (
	"fmt"

	"github.com/vegaforge/tollway/sdks/go/tollway"
)

// ParseAmount returns the canonical form of a base-unit amount string.
func ExampleParseAmount() {
	amount, err := tollway.ParseAmount("10000")
	if err != nil {
		fmt.Println("error:", err)
		return
	}
	fmt.Println(amount)
	// Output: 10000
}

// Base64URLToBytes accepts unpadded base64url input.
func ExampleBase64URLToBytes() {
	b, err := tollway.Base64URLToBytes("AQID")
	if err != nil {
		fmt.Println("error:", err)
		return
	}
	fmt.Println(b)
	// Output: [1 2 3]
}
