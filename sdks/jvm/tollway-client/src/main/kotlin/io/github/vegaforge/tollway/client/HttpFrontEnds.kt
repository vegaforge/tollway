package io.github.vegaforge.tollway.client

import io.github.vegaforge.tollway.core.TollwayErrorCode
import io.github.vegaforge.tollway.core.TollwayException
import okhttp3.Interceptor
import okhttp3.Request
import okhttp3.Response
import okio.Buffer
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.http.HttpClient
import java.net.http.HttpRequest
import java.net.http.HttpResponse
import java.nio.ByteBuffer
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ExecutionException
import java.util.concurrent.Flow
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/** Told about every payment a front end completes, with the verified, offer-bound receipt. */
public fun interface PaymentListener {
    public fun onPaid(result: PaidResult<*>)
}

/**
 * OkHttp's channel for a refused payment: OkHttp expects an [IOException]
 * from an interceptor. [failure] is the typed Tollway error; branch on its
 * `code`.
 */
public class TollwayPaymentException(
    public val failure: TollwayException,
) : IOException(failure.message, failure)

/**
 * An OkHttp application interceptor that pays 402 challenges through a
 * [TollwayPayer]. Add it with `addInterceptor`, never `addNetworkInterceptor`:
 * it resends the request. A request with a one-shot body cannot be resent and
 * is refused. Nothing is logged here; the payment header and keys never leave
 * the payer.
 */
public class TollwayInterceptor
    @JvmOverloads
    constructor(
        private val payer: TollwayPayer,
        private val listener: PaymentListener? = null,
    ) : Interceptor {
        override fun intercept(chain: Interceptor.Chain): Response {
            val request = chain.request()
            val first = chain.proceed(request)
            if (first.code != X402Settler.PAYMENT_REQUIRED) return first
            try {
                val body = bodyBytes(request)
                val challenge = PaidHttpResponse(first.code, first.headers.toMultimap(), first, first)
                val result =
                    payer.pay(
                        request.url.toString(),
                        challenge,
                        { extra ->
                            val paid =
                                chain.proceed(
                                    request
                                        .newBuilder()
                                        .apply {
                                            extra.forEach { (name, value) ->
                                                header(name, value)
                                            }
                                        }.build(),
                                )
                            PaidHttpResponse(paid.code, paid.headers.toMultimap(), paid, paid)
                        },
                        body,
                    )
                listener?.onPaid(result)
                return result.response.response
            } catch (failure: TollwayException) {
                first.close()
                throw TollwayPaymentException(failure)
            }
        }

        private fun bodyBytes(request: Request): ByteArray {
            val body = request.body ?: return ByteArray(0)
            if (body.isOneShot()) {
                throw TollwayException(TollwayErrorCode.PAYMENT_FAILED, "a one-shot request body cannot be resent with a payment")
            }
            return Buffer().also { body.writeTo(it) }.readByteArray()
        }
    }

/**
 * Pays 402 challenges for requests sent through a `java.net.http.HttpClient`.
 * The request body is read once and resent from memory, so any body
 * publisher works. Payment refusals are thrown as [TollwayException]s.
 */
public class TollwayHttpClient
    @JvmOverloads
    constructor(
        private val client: HttpClient,
        private val payer: TollwayPayer,
        private val listener: PaymentListener? = null,
    ) {
        /** Sends [request], paying a 402 if one comes back. */
        @Throws(IOException::class, InterruptedException::class)
        public fun <T> send(
            request: HttpRequest,
            handler: HttpResponse.BodyHandler<T>,
        ): HttpResponse<T> {
            val body = request.bodyPublisher().map { bytesOf(it) }.orElse(ByteArray(0))
            val replayable = withBody(request, body, emptyMap())
            val first = client.send(replayable, handler)
            if (first.statusCode() != X402Settler.PAYMENT_REQUIRED) return first
            val result =
                payer.pay(
                    request.uri().toString(),
                    PaidHttpResponse(first.statusCode(), first.headers().map(), first),
                    { extra ->
                        val paid =
                            try {
                                client.send(withBody(request, body, extra), handler)
                            } catch (interrupted: InterruptedException) {
                                Thread.currentThread().interrupt()
                                // Sent or not, the outcome is unknown: the settler treats this IOException as ambiguous.
                                throw IOException("interrupted while sending the paid request", interrupted)
                            }
                        PaidHttpResponse(paid.statusCode(), paid.headers().map(), paid)
                    },
                    body,
                )
            listener?.onPaid(result)
            return result.response.response
        }

        private fun withBody(
            request: HttpRequest,
            body: ByteArray,
            extra: Map<String, String>,
        ): HttpRequest {
            val publisher =
                if (request.bodyPublisher().isPresent) {
                    HttpRequest.BodyPublishers.ofByteArray(
                        body,
                    )
                } else {
                    HttpRequest.BodyPublishers.noBody()
                }
            val builder = HttpRequest.newBuilder(request) { _, _ -> true }.method(request.method(), publisher)
            extra.forEach { (name, value) -> builder.setHeader(name, value) }
            return builder.build()
        }

        private fun bytesOf(publisher: HttpRequest.BodyPublisher): ByteArray {
            val out = ByteArrayOutputStream()
            val done = CompletableFuture<Unit>()
            publisher.subscribe(
                object : Flow.Subscriber<ByteBuffer> {
                    override fun onSubscribe(subscription: Flow.Subscription) = subscription.request(Long.MAX_VALUE)

                    override fun onNext(item: ByteBuffer) {
                        val chunk = ByteArray(item.remaining())
                        item.get(chunk)
                        out.write(chunk)
                    }

                    override fun onError(throwable: Throwable) {
                        done.completeExceptionally(throwable)
                    }

                    override fun onComplete() {
                        done.complete(Unit)
                    }
                },
            )
            try {
                done.get(BODY_READ_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (failed: ExecutionException) {
                throw IOException("could not read the request body: ${failed.cause?.message}", failed)
            } catch (slow: TimeoutException) {
                throw IOException("the request body publisher did not complete in $BODY_READ_TIMEOUT_SECONDS seconds", slow)
            }
            return out.toByteArray()
        }

        private companion object {
            const val BODY_READ_TIMEOUT_SECONDS = 30L
        }
    }
