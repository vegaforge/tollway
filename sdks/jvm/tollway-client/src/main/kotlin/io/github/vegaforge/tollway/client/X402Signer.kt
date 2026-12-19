package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import org.stellar.sdk.Auth
import org.stellar.sdk.KeyPair
import org.stellar.sdk.StrKey
import org.stellar.sdk.xdr.HashIDPreimage
import org.stellar.sdk.xdr.SCVal

/**
 * Signs the Soroban authorization entry of an x402 `exact` payment. The
 * settler hands over the authorization preimage and never sees a secret, so
 * an implementation can sign in an HSM, a KMS or a wallet.
 */
public interface X402Signer {
    /** The `G...` account the payment is drawn from: the `from` of the SEP-41 transfer. */
    public val address: String

    /**
     * Signs [preimage] and returns the signature value the account contract
     * expects. For a classic Stellar account that is
     * [Auth.defaultAccountSignatureScVal] over [Auth.authorizationPayloadHash].
     */
    public fun signAuthEntry(preimage: HashIDPreimage): SCVal
}

/**
 * An [X402Signer] over an in-memory Ed25519 key. [toString] names only the
 * address, so the key never reaches a log line.
 */
public class KeypairX402Signer private constructor(
    private val keyPair: KeyPair,
) : X402Signer {
    override val address: String = keyPair.accountId

    override fun signAuthEntry(preimage: HashIDPreimage): SCVal =
        Auth.defaultAccountSignatureScVal(keyPair.publicKey, keyPair.sign(Auth.authorizationPayloadHash(preimage)))

    override fun toString(): String = "KeypairX402Signer(address=$address)"

    public companion object {
        /** A signer for the `S...` secret seed. Throws `invalid-signing-key` for anything else. */
        @JvmStatic
        public fun fromSecretSeed(seed: CharArray): KeypairX402Signer {
            if (!StrKey.isValidEd25519SecretSeed(seed)) {
                throw TollwayException(TollwayErrorCode.INVALID_SIGNING_KEY, "the x402 signer needs an S... Stellar secret seed")
            }
            return KeypairX402Signer(KeyPair.fromSecretSeed(seed))
        }

        /** A signer for the `S...` secret seed. Prefer the [CharArray] form, which the caller can wipe. */
        @JvmStatic
        public fun fromSecretSeed(seed: String): KeypairX402Signer = fromSecretSeed(seed.toCharArray())
    }
}
