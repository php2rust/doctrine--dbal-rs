CREATE USER cert_user@'%' IDENTIFIED BY 'secret' REQUIRE X509;
CREATE USER tls_user@'%' IDENTIFIED BY 'secret' REQUIRE SSL;
CREATE USER plain_user@'%' IDENTIFIED BY 'secret';
GRANT ALL ON doctrine_tests.* TO cert_user@'%', tls_user@'%', plain_user@'%';
