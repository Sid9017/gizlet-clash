FROM golang:1.26.8-bookworm
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends iproute2 openssh-server libcap2-bin > /dev/null && ip -V && command -v sshd && command -v setpriv
# Match the minimal Gizlet OS image: iproute2 must accept numeric selectors.
RUN : > /etc/protocols
