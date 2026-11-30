//go:build !linux && !windows

package web

import (
	"context"
	"errors"
)

var errProvisionUnsupported = errors.New("управление воркерами поддерживается только на Linux")

type unsupportedProvisioner struct{}

func newLinuxProvisioner() provisionBackend { return unsupportedProvisioner{} }

func (unsupportedProvisioner) EnsureWorker(context.Context, ProvisionRequest) (ProvisionResponse, error) {
	return ProvisionResponse{}, errProvisionUnsupported
}
func (unsupportedProvisioner) UpdateWorker(context.Context, UpdateLimitsRequest) error {
	return errProvisionUnsupported
}
func (unsupportedProvisioner) FreezeWorker(context.Context, string) error {
	return errProvisionUnsupported
}
func (unsupportedProvisioner) UnfreezeWorker(context.Context, string) error {
	return errProvisionUnsupported
}
func (unsupportedProvisioner) KickWorker(context.Context, string) error {
	return errProvisionUnsupported
}
func (unsupportedProvisioner) DeleteWorker(context.Context, DeleteWorkerRequest) error {
	return errProvisionUnsupported
}
func (unsupportedProvisioner) WorkerStats(context.Context) (map[string]WorkerStats, error) {
	return nil, errProvisionUnsupported
}
func (unsupportedProvisioner) PrepareTools(context.Context) error {
	return errProvisionUnsupported
}
func syncSharedTools(context.Context, bool) error {
	return errProvisionUnsupported
}
