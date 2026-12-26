# COPR runs this as root in a clean Fedora to turn the repository into a source package.
srpm:
	dnf -y install cargo git-core rpm-build tar xz
	sh packaging/fedora/srpm.sh "$(outdir)"
