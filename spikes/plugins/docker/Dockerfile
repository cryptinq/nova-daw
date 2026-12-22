# Reference plugin bench (docs/architecture.md, "Banc d'essai"): Ubuntu 24.04 with the
# open-source test plugins. Binaries are built on the host and mounted at /work.
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      dragonfly-reverb-vst3 dpf-plugins-vst3 zam-plugins dpf-plugins-vst zynaddsubfx-vst \
      libx11-6 libxext6 libxrandr2 libxcursor1 libxinerama1 libgl1 libcairo2 libpango-1.0-0 \
      libasound2t64 libjack-jackd2-0 ca-certificates xvfb libgl1-mesa-dri \
 && (apt-get install -y --no-install-recommends lsp-plugins-vst3 \
     || apt-get install -y --no-install-recommends -t noble-backports lsp-plugins-vst3) \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /work
