//go:build !windows

package web

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"math/big"
	"net"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/quic-go/quic-go"
)

const (
	p2pMagic         = "SRVP"
	p2pOpRead        = 0
	p2pOpWrite       = 1
	p2pHeaderSize    = 49
	p2pMaxChunkBytes = 16 << 20 // 16 MiB
)

type p2pTicket struct {
	absPath   string
	direction string // "download" | "upload"
	uploadID  string
	readOnly  bool
	expiresAt time.Time
}

type quicDataPlane struct {
	mu         sync.Mutex
	hub        *hub
	listener   *quic.Listener
	udpPort    int
	certSHA256 string
	tickets    map[[32]byte]p2pTicket
}

func newQuicDataPlane(h *hub) *quicDataPlane {
	return &quicDataPlane{
		hub:     h,
		tickets: make(map[[32]byte]p2pTicket),
	}
}

func generateEphemeralCert() (tls.Certificate, string, error) {
	_, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return tls.Certificate{}, "", err
	}
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 128))
	if err != nil {
		return tls.Certificate{}, "", err
	}
	tmpl := x509.Certificate{
		SerialNumber: serial,
		Subject:      pkix.Name{CommonName: "srv-p2p"},
		DNSNames:     []string{"srv-p2p"},
		NotBefore:    time.Now().Add(-5 * time.Minute),
		NotAfter:     time.Now().Add(365 * 24 * time.Hour),
		KeyUsage:     x509.KeyUsageDigitalSignature,
		ExtKeyUsage:  []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}
	der, err := x509.CreateCertificate(rand.Reader, &tmpl, &tmpl, priv.Public(), priv)
	if err != nil {
		return tls.Certificate{}, "", err
	}
	sum := sha256.Sum256(der)
	cert := tls.Certificate{
		Certificate: [][]byte{der},
		PrivateKey:  priv,
	}
	return cert, hex.EncodeToString(sum[:]), nil
}

func (q *quicDataPlane) ensureStarted() (int, string, error) {
	q.mu.Lock()
	defer q.mu.Unlock()
	if q.listener != nil {
		return q.udpPort, q.certSHA256, nil
	}

	cert, certHex, err := generateEphemeralCert()
	if err != nil {
		return 0, "", err
	}
	tlsConf := &tls.Config{
		Certificates: []tls.Certificate{cert},
		NextProtos:   []string{"srv-p2p-v1"},
		MinVersion:   tls.VersionTLS13,
	}
	qConf := &quic.Config{
		MaxIncomingStreams:             64,
		InitialStreamReceiveWindow:     8 << 20,
		MaxStreamReceiveWindow:         16 << 20,
		InitialConnectionReceiveWindow: 16 << 20,
		MaxConnectionReceiveWindow:     32 << 20,
		MaxIdleTimeout:                 30 * time.Second,
	}

	// Pick SRV_P2P_UDP if explicitly configured, otherwise bind the first free UDP port
	// in 60443..60499 (already permitted by the mosh 60000:61000/udp range on srv1).
	var ln *quic.Listener
	if envAddr := strings.TrimSpace(os.Getenv("SRV_P2P_UDP")); envAddr != "" {
		ln, err = quic.ListenAddr(envAddr, tlsConf, qConf)
		if err != nil {
			return 0, "", err
		}
	} else {
		var lastErr error
		for port := 60443; port <= 60499; port++ {
			ln, lastErr = quic.ListenAddr(":"+strconv.Itoa(port), tlsConf, qConf)
			if lastErr == nil {
				break
			}
		}
		if ln == nil {
			// Fallback to any ephemeral UDP port (e.g. unit tests).
			ln, err = quic.ListenAddr("127.0.0.1:0", tlsConf, qConf)
			if err != nil {
				if lastErr != nil {
					return 0, "", lastErr
				}
				return 0, "", err
			}
		}
	}

	udpAddr, ok := ln.Addr().(*net.UDPAddr)
	if !ok {
		_ = ln.Close()
		return 0, "", errors.New("unexpected listener address")
	}
	q.listener = ln
	q.udpPort = udpAddr.Port
	q.certSHA256 = certHex

	go q.acceptLoop(ln)
	return q.udpPort, q.certSHA256, nil
}

func (q *quicDataPlane) issueTicket(t p2pTicket) (string, int, string, error) {
	port, certHex, err := q.ensureStarted()
	if err != nil {
		return "", 0, "", err
	}
	var tok [32]byte
	if _, err := rand.Read(tok[:]); err != nil {
		return "", 0, "", err
	}
	now := time.Now()
	q.mu.Lock()
	for k, existing := range q.tickets {
		if now.After(existing.expiresAt) {
			delete(q.tickets, k)
		}
	}
	q.tickets[tok] = t
	q.mu.Unlock()
	return hex.EncodeToString(tok[:]), port, certHex, nil
}

func (q *quicDataPlane) lookupTicket(tok [32]byte) (p2pTicket, bool) {
	q.mu.Lock()
	defer q.mu.Unlock()
	t, ok := q.tickets[tok]
	if !ok || time.Now().After(t.expiresAt) {
		if ok {
			delete(q.tickets, tok)
		}
		return p2pTicket{}, false
	}
	return t, true
}

func (q *quicDataPlane) acceptLoop(ln *quic.Listener) {
	for {
		conn, err := ln.Accept(context.Background())
		if err != nil {
			return
		}
		go q.handleConn(conn)
	}
}

func (q *quicDataPlane) handleConn(conn quic.Connection) {
	defer conn.CloseWithError(0, "closed")
	for {
		stream, err := conn.AcceptStream(conn.Context())
		if err != nil {
			return
		}
		go q.handleStream(stream)
	}
}

func (q *quicDataPlane) handleStream(stream quic.Stream) {
	defer stream.Close()
	_ = stream.SetDeadline(time.Now().Add(45 * time.Second))

	var hdr [p2pHeaderSize]byte
	if _, err := io.ReadFull(stream, hdr[:]); err != nil {
		return
	}
	if string(hdr[0:4]) != p2pMagic {
		return
	}
	op := hdr[4]
	var tok [32]byte
	copy(tok[:], hdr[5:37])
	offset := int64(binary.LittleEndian.Uint64(hdr[37:45]))
	length := binary.LittleEndian.Uint32(hdr[45:49])

	writeErr := func(msg string) {
		_, _ = stream.Write(append([]byte{1}, []byte(msg)...))
	}

	if offset < 0 || length == 0 || length > p2pMaxChunkBytes {
		writeErr("invalid range")
		return
	}
	ticket, ok := q.lookupTicket(tok)
	if !ok {
		writeErr("invalid or expired ticket")
		return
	}

	switch op {
	case p2pOpRead:
		if ticket.direction != "download" {
			writeErr("wrong direction")
			return
		}
		f, err := os.Open(ticket.absPath)
		if err != nil {
			writeErr(err.Error())
			return
		}
		defer f.Close()
		buf := make([]byte, length)
		n, err := f.ReadAt(buf, offset)
		if err != nil && !errors.Is(err, io.EOF) {
			writeErr(err.Error())
			return
		}
		if uint32(n) != length {
			writeErr(fmt.Sprintf("short read: %d/%d", n, length))
			return
		}
		if _, err := stream.Write([]byte{0}); err != nil {
			return
		}
		_, _ = stream.Write(buf)

	case p2pOpWrite:
		if ticket.direction != "upload" || ticket.readOnly || ticket.uploadID == "" {
			writeErr("upload forbidden")
			return
		}
		buf := make([]byte, length)
		if _, err := io.ReadFull(stream, buf); err != nil {
			writeErr(err.Error())
			return
		}
		if err := q.hub.writeUploadChunkData(ticket.uploadID, offset, buf); err != nil {
			writeErr(err.Error())
			return
		}
		_, _ = stream.Write([]byte{0})

	default:
		writeErr("unknown op")
	}
}
