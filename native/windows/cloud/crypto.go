package cloud

import (
	"bytes"
	"crypto/rand"
	"encoding/binary"
	"errors"
	"io"
	"strings"
	"unicode/utf8"

	"github.com/minio/sio"
	"golang.org/x/crypto/argon2"
)

const suffix = ".rottent-aes"
const magic = "ROTAES02"
const saltSize = 16

var errKey = errors.New("Clé AES absente, incorrecte ou fichier endommagé.")

func cipherConfig(password string, salt []byte) sio.Config {
	return sio.Config{
		MinVersion: sio.Version20, MaxVersion: sio.Version20,
		CipherSuites: []byte{sio.AES_GCM},
		Key:          argon2.IDKey([]byte(password), salt, 3, 32*1024, 2, 32),
	}
}

// The first 1024 bytes INSIDE the authenticated stream contain the padded
// relative path. A single ranged GET of the first DARE package suffices to
// browse names. The payload cannot be separated from its authenticated name.
const nameBytes = 1024
const firstPackage = int64(headerBytes) + (64 << 10) + 32

func encrypt(src io.Reader, size int64, password, name string) (io.Reader, int64, error) {
	if password == "" {
		return nil, 0, errKey
	}
	if name == "" || len(name) > nameBytes || strings.ContainsRune(name, 0) || !utf8.ValidString(name) {
		return nil, 0, errPath
	}
	var metadata [nameBytes]byte
	copy(metadata[:], name)
	salt := make([]byte, saltSize)
	rand.Read(salt)
	n, err := sio.EncryptedSize(uint64(size) + nameBytes)
	if err != nil {
		return nil, 0, err
	}
	cfg := cipherConfig(password, salt)
	defer clear(cfg.Key)
	body, err := sio.EncryptReader(io.MultiReader(bytes.NewReader(metadata[:]), src), cfg)
	if err != nil {
		return nil, 0, err
	}
	header := append([]byte(magic), salt...)
	return io.MultiReader(bytes.NewReader(header), body), int64(n) + int64(len(header)), nil
}

func decrypt(src io.Reader, password string) (io.Reader, string, error) {
	header := make([]byte, len(magic)+saltSize)
	if _, err := io.ReadFull(src, header); err != nil || password == "" {
		return nil, "", errKey
	}
	var body io.Reader
	salt := header[len(magic):]
	switch string(header[:len(magic)]) {
	case magic:
		cfg := cipherConfig(password, salt)
		defer clear(cfg.Key)
		var err error
		body, err = sio.DecryptReader(src, cfg)
		if err != nil {
			return nil, "", errKey
		}
	case segmentedMagic:
		var length [8]byte
		if _, err := io.ReadFull(src, length[:]); err != nil {
			return nil, "", errKey
		}
		size := binary.BigEndian.Uint64(length[:])
		if size <= chunk || size > 5<<40 {
			return nil, "", errKey
		}
		body = &segmentReader{s: newSegments(int64(size), salt, password), src: src}
	default:
		return nil, "", errKey
	}
	var metadata [nameBytes]byte
	if _, err := io.ReadFull(body, metadata[:]); err != nil {
		return nil, "", errKey
	}
	name := string(bytes.TrimRight(metadata[:], "\x00"))
	if name == "" || strings.ContainsAny(name, "\x00\r\n") || !utf8.ValidString(name) {
		return nil, "", errKey
	}
	return body, name, nil
}
