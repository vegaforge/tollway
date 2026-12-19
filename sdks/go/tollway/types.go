package tollway

// Settlement models.
const (
	ModelX402       SettlementModel = "x402"
	ModelMPPCharge  SettlementModel = "mpp-charge"
	ModelMPPChannel SettlementModel = "mpp-channel"
)

type SettlementModel string

type StellarNetwork string

const (
	NetworkTestnet StellarNetwork = "testnet"
	NetworkMainnet StellarNetwork = "mainnet"
)

// PaymentOffer is Tollway's view of a 402 challenge offer.
type PaymentOffer struct {
	Resource            string            `json:"resource"`
	Amount              string            `json:"amount"`
	Asset               string            `json:"asset"`
	PayTo               string            `json:"payTo"`
	Network             StellarNetwork    `json:"network"`
	Models              []SettlementModel `json:"models"`
	MPPSessionSupported *bool             `json:"mppSessionSupported,omitempty"`
	FacilitatorURL      string            `json:"facilitatorUrl,omitempty"`
	Quote               string            `json:"quote,omitempty"`
}
