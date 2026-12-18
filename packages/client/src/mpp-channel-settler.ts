Implement ClientSettler:
On settle: if no open channel for offer → open on demand (deposit from #340 sizing).
Register with gate via TOLLWAY-CHANNEL header (C… contract id).
Pay with cumulative voucher the gate accepts (same wire as server handler).
Return receipt from TOLLWAY-RECEIPT only — never invent a signature.
Map refused voucher / closed channel to existing TollwayError codes from docs.
Export factory e.g. createMppChannelSettler(options) mirroring charge settler options (signer, network, channel manager/adapter).
