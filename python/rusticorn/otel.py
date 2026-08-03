"""Optional OpenTelemetry instrumentation."""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from rusticorn.config import Config


def setup_otel(config: Config) -> None:
    """Configure OpenTelemetry metrics/traces when [otel] extra is installed."""
    if not config.enable_otel:
        return
    try:
        from opentelemetry import metrics, trace
        from opentelemetry.exporter.otlp.proto.grpc.metric_exporter import (
            OTLPMetricExporter,
        )
        from opentelemetry.exporter.otlp.proto.grpc.trace_exporter import (
            OTLPSpanExporter,
        )
        from opentelemetry.sdk.metrics import MeterProvider
        from opentelemetry.sdk.metrics.export import PeriodicExportingMetricReader
        from opentelemetry.sdk.resources import Resource
        from opentelemetry.sdk.trace import TracerProvider
        from opentelemetry.sdk.trace.export import BatchSpanProcessor
    except ImportError as exc:
        msg = "Install otel extras: pip install rusticorn[otel]"
        raise RuntimeError(msg) from exc

    resource = Resource.create({"service.name": config.otel_service_name or "rusticorn"})
    endpoint = config.otel_endpoint or "http://localhost:4317"

    tracer_provider = TracerProvider(resource=resource)
    tracer_provider.add_span_processor(
        BatchSpanProcessor(OTLPSpanExporter(endpoint=endpoint, insecure=True))
    )
    trace.set_tracer_provider(tracer_provider)

    reader = PeriodicExportingMetricReader(
        OTLPMetricExporter(endpoint=endpoint, insecure=True)
    )
    metrics.set_meter_provider(MeterProvider(resource=resource, metric_readers=[reader]))


def wrap_app_with_tracing(app: Any) -> Any:
    """Wrap an ASGI app with per-request OpenTelemetry spans."""
    try:
        from opentelemetry import trace
        from opentelemetry.trace import SpanKind, Status, StatusCode
    except ImportError:
        return app

    tracer = trace.get_tracer("rusticorn")

    async def tracing_app(scope: dict[str, Any], receive: Any, send: Any) -> None:
        if scope.get("type") not in {"http", "websocket"}:
            await app(scope, receive, send)
            return

        if scope["type"] == "http":
            name = f"{scope.get('method', 'GET')} {scope.get('path', '/')}"
        else:
            name = f"WS {scope.get('path', '/')}"

        with tracer.start_as_current_span(name, kind=SpanKind.SERVER) as span:
            span.set_attribute("http.scheme", scope.get("scheme", ""))
            span.set_attribute("http.target", scope.get("path", ""))
            if client := scope.get("client"):
                span.set_attribute("net.peer.ip", client[0])

            status_code = 500

            async def send_wrapper(message: dict[str, Any]) -> None:
                nonlocal status_code
                if message["type"] == "http.response.start":
                    status_code = message.get("status", 500)
                await send(message)

            try:
                await app(scope, receive, send_wrapper)
            except Exception as exc:
                span.record_exception(exc)
                span.set_status(Status(StatusCode.ERROR, str(exc)))
                raise
            else:
                if scope["type"] == "http":
                    span.set_attribute("http.status_code", status_code)
                    if status_code >= 500:
                        span.set_status(Status(StatusCode.ERROR))

    return tracing_app
