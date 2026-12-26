#!/usr/bin/env python3
"""Makes an Extend service on the computer that runs Docker answer on this container's own 127.0.0.1.

    forward-service.py http://host.docker.internal:8480 [port]

The app accepts plain http from its own machine only, so in a container it can't be pointed at the host's service.
This passes every connection on 127.0.0.1:<port> (default: the service's own port) to it, byte for byte.
"""
import asyncio
import sys
from urllib.parse import urlsplit


async def copy(reader, writer):
    try:
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()
        writer.write_eof()
    except (ConnectionError, OSError):
        writer.close()


async def main():
    service = urlsplit(sys.argv[1])
    port = int(sys.argv[2]) if len(sys.argv) > 2 else service.port or 80

    async def connection(reader, writer):
        try:
            up_reader, up_writer = await asyncio.open_connection(service.hostname, service.port or 80)
        except OSError as error:
            print(f"forward-service: {service.netloc}: {error}", file=sys.stderr, flush=True)
            writer.close()
            return
        await asyncio.gather(copy(reader, up_writer), copy(up_reader, writer))
        up_writer.close()
        writer.close()

    server = await asyncio.start_server(connection, "127.0.0.1", port)
    async with server:
        await server.serve_forever()


asyncio.run(main())
