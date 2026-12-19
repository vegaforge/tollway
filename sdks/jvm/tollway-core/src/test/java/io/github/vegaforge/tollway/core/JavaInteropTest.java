package io.github.vegaforge.tollway.core;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.vegaforge.tollway.core.json.StrictJson;
import io.github.vegaforge.tollway.core.policy.PaymentIntent;
import io.github.vegaforge.tollway.core.policy.Policy;
import io.github.vegaforge.tollway.core.policy.PolicyEngine;
import io.github.vegaforge.tollway.core.policy.PolicyReservationAttempt;
import io.github.vegaforge.tollway.core.policy.PolicyValidationException;
import io.github.vegaforge.tollway.core.receipt.Ed25519Signer;
import io.github.vegaforge.tollway.core.receipt.Ed25519Verifier;
import io.github.vegaforge.tollway.core.receipt.ReceiptBody;
import io.github.vegaforge.tollway.core.receipt.ReceiptFailure;
import io.github.vegaforge.tollway.core.receipt.ReceiptVerification;
import io.github.vegaforge.tollway.core.receipt.Receipts;
import io.github.vegaforge.tollway.core.receipt.SettlementReference;
import io.github.vegaforge.tollway.core.receipt.SignedReceipt;
import java.math.BigInteger;
import java.time.Clock;
import java.time.Instant;
import java.time.ZoneOffset;
import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.Test;

/** The core API called the way a Java service would call it: static methods, no Kotlin types. */
class JavaInteropTest {
    private static final String SEED = "TM0Imyj_ltqdtsNG7BFOD1uKMZ81q6Yk2oz27U-4pvs";

    @Test
    void offersHashAndAmountsAreBigIntegers() {
        PaymentOffer offer = new PaymentOffer(
                "https://api.example.com/quotes/latest",
                "10000000",
                "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
                "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM",
                StellarNetwork.TESTNET,
                List.of(SettlementModel.X402));
        assertEquals(BigInteger.valueOf(10_000_000L), offer.getAmountValue());
        assertEquals(BigInteger.valueOf(42), Amounts.parse("42"));
        assertEquals(offer.hash(), OfferHash.hash(offer.toJson()));
    }

    @Test
    void receiptsSignAndVerifyWithJavaTypes() {
        Ed25519Signer signer = Ed25519Signer.fromSeed(SEED, "rfc8032-test2");
        ReceiptBody body = ReceiptBody.v1(
                "rcpt-java",
                "GPAYER",
                "GPAYEE",
                "10000000",
                "CASSET",
                "https://api.example.com/quotes/latest",
                SettlementModel.X402,
                new SettlementReference.Transaction("a".repeat(64)),
                StellarNetwork.TESTNET,
                Instant.parse("2026-12-18T00:00:00Z"));
        SignedReceipt signed = Receipts.sign(body, signer);

        ReceiptVerification ok = Receipts.verify(signed.toJson(), Ed25519Verifier.forSigner(signer));
        assertTrue(ok.getValid());

        // A Java lambda is a verifier, and its exception is reported, not thrown.
        ReceiptVerification refused = Receipts.verify(signed.toJson(), input -> {
            throw new IllegalStateException("no keys loaded");
        });
        assertFalse(refused.getValid());
        assertEquals(ReceiptFailure.VERIFIER_FAILED, refused.getFailure());
    }

    @Test
    void errorsAreUncheckedWithStableCodes() {
        TollwayException error = assertThrows(TollwayException.class, () -> Amounts.parse("1.5"));
        assertEquals(TollwayErrorCode.INVALID_AMOUNT, error.getCode());
        assertEquals("invalid-amount", error.getCode().getWire());
        assertEquals(TollwayErrorCode.INVALID_AMOUNT, TollwayErrorCode.fromWire("invalid-amount"));
    }

    @Test
    void headersTakePlainJavaMaps() {
        Map<String, List<String>> headers = Map.of("authorization", List.of("Bearer x, Payment abc"));
        assertEquals("Payment abc", Headers.readMppCredential(headers));
        assertEquals(
                "{\"a\":1}",
                Headers.decodeTollway(Headers.encodeTollway(StrictJson.parse("{\"a\":1}")))
                        .toString());
    }

    @Test
    void policyEngineReservesAndCommitsFromJava() {
        Policy policy = Policy.parse("{\"policyVersion\":1,\"budgets\":{\"daily\":\"100\"}}");
        Clock clock = Clock.fixed(Instant.parse("2026-06-10T12:00:00Z"), ZoneOffset.UTC);
        PolicyEngine engine = new PolicyEngine(policy, clock);
        PaymentIntent intent = PaymentIntent.of("GSERVICE", "/api/quotes", "60", "USDC:GA5Z");

        PolicyReservationAttempt first = engine.reserve(intent);
        assertTrue(first.getTrace().getAllowed());
        engine.commit(first.getReservation());

        PolicyReservationAttempt second = engine.reserve(intent);
        assertFalse(second.getTrace().getAllowed());
        assertEquals(null, second.getReservation());
        assertEquals("budget", engine.decide(intent).getRule());

        PolicyValidationException invalid =
                assertThrows(PolicyValidationException.class, () -> Policy.parse("{\"budgets\":{\"dialy\":\"1\"}}"));
        assertEquals("budgets.dialy", invalid.getIssues().get(0).pathLabel());
        assertEquals(TollwayErrorCode.INVALID_POLICY, invalid.getCode());
    }
}
