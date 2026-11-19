package web

import (
	"crypto/tls"
	"crypto/x509"
	"errors"
	"net"
	"os"
	"path/filepath"
	"strconv"
)

func deviceListener(address, credentials string) (net.Listener, error) {
	// Set up verification before opening a network socket; there is no HTTP
	// or password-only fallback on the personal device gateway.
	_, port, err := net.SplitHostPort(address)
	if err != nil {
		return nil, err
	}
	n, err := strconv.Atoi(port)
	if err != nil || n < 1 || n > 65535 {
		return nil, errors.New("неверный порт TLS")
	}
	ca, err := os.ReadFile(filepath.Join(credentials, "client-ca.pem"))
	if err != nil {
		return nil, err
	}
	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(ca) {
		return nil, errors.New("неверный CA устройства")
	}
	cert, err := tls.LoadX509KeyPair(filepath.Join(credentials, "server.crt"), filepath.Join(credentials, "server.key"))
	if err != nil {
		return nil, err
	}
	config := &tls.Config{MinVersion: tls.VersionTLS13, ClientAuth: tls.RequireAndVerifyClientCert, ClientCAs: roots, Certificates: []tls.Certificate{cert}}
	return tls.Listen("tcp", address, config)
}
