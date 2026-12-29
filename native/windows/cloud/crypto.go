package cloud

import (
	"bytes"
	"crypto/rand"
	"errors"
	"io"

	"github.com/minio/sio"
	"golang.org/x/crypto/argon2"
)

const suffix = ".rottent-aes"
const magic = "ROTAES01"
const saltSize = 16

var errKey = errors.New("Clé AES absente, incorrecte ou fichier endommagé.")

func cipherConfig(password string, salt []byte) sio.Config {
	return sio.Config{
		MinVersion: sio.Version20, MaxVersion: sio.Version20,
		CipherSuites: []byte{sio.AES_GCM},
		Key:          argon2.IDKey([]byte(password), salt, 3, 32*1024, 2, 32),
	}
}

// A fixed prefix inside the authenticated stream covers empty files too.
func encrypt(src io.Reader, size int64, password string) (io.Reader, int64, error) {
	if password == "" {
		return nil, 0, errKey
	}
	salt := make([]byte, saltSize)
	rand.Read(salt)
	n, err := sio.EncryptedSize(uint64(size) + 1)
	if err != nil {
		return nil, 0, err
	}
	cfg := cipherConfig(password, salt)
	defer clear(cfg.Key)
	body, err := sio.EncryptReader(io.MultiReader(bytes.NewReader([]byte{1}), src), cfg)
	if err != nil {
		return nil, 0, err
	}
	header := append([]byte(magic), salt...)
	return io.MultiReader(bytes.NewReader(header), body), int64(n) + int64(len(header)), nil
}

func decrypt(src io.Reader, password string) (io.Reader, error) {
	header := make([]byte, len(magic)+saltSize)
	if _, err := io.ReadFull(src, header); err != nil || string(header[:len(magic)]) != magic || password == "" {
		return nil, errKey
	}
	cfg := cipherConfig(password, header[len(magic):])
	defer clear(cfg.Key)
	body, err := sio.DecryptReader(src, cfg)
	var marker [1]byte
	if err != nil {
		return nil, errKey
	}
	if _, err = io.ReadFull(body, marker[:]); err != nil || marker[0] != 1 {
		return nil, errKey
	}
	return body, nil
}
