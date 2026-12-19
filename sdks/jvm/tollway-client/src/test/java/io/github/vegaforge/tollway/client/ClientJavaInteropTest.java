package io.github.vegaforge.tollway.client;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.vegaforge.tollway.core.PaymentOffer;
import io.github.vegaforge.tollway.core.SettlementModel;
import io.github.vegaforge.tollway.core.StellarNetwork;
import io.github.vegaforge.tollway.core.TollwayErrorCode;
import io.github.vegaforge.tollway.core.TollwayException;
import io.github.vegaforge.tollway.core.policy.Policy;
import io.github.vegaforge.tollway.core.policy.PolicyEngine;
import java.math.BigInteger;
import java.net.http.HttpClient;
import java.util.List;
import java.util.Map;
import java.util.Set;
import okhttp3.OkHttpClient;
import org.junit.jupiter.api.Test;

/** The client API called the way a Java service would call it. */
class ClientJavaInteropTest {
    private static final String ASSET = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";
    private static final String PAYEE = "GCTHD7TCXZCPI4FYJNSE6EPX5PCBWY4H63RIOS7RN2KKPDP5LIZVAHSG";
    private static final String SEED = "SBDNBR6VLSK6B3SUNMKNWT3XUU3XHL4NVGGCT3CKSXMUELF4L5G6SYHQ";

    @Test
    void buildsAPayerAndBothFrontEnds() {
        TollwayPayer payer = TollwayPayer.builder()
                .network(StellarNetwork.TESTNET)
                .signer(KeypairX402Signer.fromSecretSeed(SEED.toCharArray()))
                .policy(new PolicyEngine(Policy.parse("{\"budgets\":{\"daily\":\"25000\"}}")))
                .offerChecks(new OfferChecks(Map.of(ASSET, BigInteger.valueOf(50_000)), Set.of(PAYEE), Set.of(ASSET)))
                .maxAttempts(3)
                .build();

        OkHttpClient okHttp = new OkHttpClient.Builder()
                .addInterceptor(new TollwayInterceptor(payer, result -> {}))
                .build();
        TollwayHttpClient javaHttp = new TollwayHttpClient(HttpClient.newHttpClient(), payer);

        assertEquals(StellarNetwork.TESTNET, payer.network());
        assertEquals(1, okHttp.interceptors().size());
        assertTrue(javaHttp != null);
    }

    @Test
    void offerChecksThrowTypedExceptions() {
        PaymentOffer offer = new PaymentOffer(
                "https://api.example.com/quotes",
                "60000",
                ASSET,
                PAYEE,
                StellarNetwork.TESTNET,
                List.of(SettlementModel.X402));
        OfferChecks checks = new OfferChecks(Map.of(ASSET, BigInteger.valueOf(50_000)));

        OfferRejectedException thrown = assertThrows(
                OfferRejectedException.class,
                () -> OfferChecks.run(offer, "https://api.example.com/quotes", StellarNetwork.TESTNET, checks));

        assertEquals(OfferCheckName.MAX_AMOUNT, thrown.getCheckName());
        assertEquals(TollwayErrorCode.OFFER_REJECTED, thrown.getCode());
    }

    @Test
    void aMissingChallengeIsPaymentFailed() {
        TollwayException thrown = assertThrows(
                TollwayException.class,
                () -> Challenges.offer(Map.of(), "https://api.example.com/quotes", StellarNetwork.TESTNET));

        assertEquals(TollwayErrorCode.PAYMENT_FAILED, thrown.getCode());
        assertEquals("/quotes", ReceiptBinding.resourceIdentity("https://api.example.com/quotes"));
    }

    @Test
    void anInvalidSeedIsRefusedWithoutEchoingIt() {
        TollwayException thrown =
                assertThrows(TollwayException.class, () -> KeypairX402Signer.fromSecretSeed("not-a-seed"));

        assertEquals(TollwayErrorCode.INVALID_SIGNING_KEY, thrown.getCode());
        assertTrue(!thrown.getMessage().contains("not-a-seed"));
    }
}
